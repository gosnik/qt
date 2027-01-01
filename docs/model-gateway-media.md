# Media inputs and model jobs

The Qt model gateway on port 4000 accepts authenticated uploads and background inference jobs. Existing synchronous model routes also accept upload references. Use the same bearer token as for `/v1/models`.

## Qt desktop

Open **qt → Model jobs…** and enter the gateway URL and API key. The desktop reads defaults from `QT_MODEL_GATEWAY_URL` and `QT_SERVER_API_KEY`. The URL defaults to `http://plex.local:4000`.

Choose a task and model, then attach files with **Browse files…**, drag and drop, or a local path. Select each video's attachment role and use the arrows to order references. For four-view 3D, attach front, right, back and left in that order. **Submit job** uploads the files and begins polling. Use **Copy job ID** to reopen it later and **Save result** to write a completed output. Saving preserves files that already exist at the chosen path.

For worker-specific options, choose **Custom request**, enter the endpoint path, and edit its JSON. For example, put `{"attachment":1}` in a media field to use the first attached file. Add `"encoding":"base64"` to that object when the worker expects raw base64.

## Upload and reference a file

Send one file's bytes as the request body. Set its media type in `Content-Type`.

```sh
curl -fsS http://plex.local:4000/v1/assets \
  -H "Authorization: Bearer $QT_SERVER_API_KEY" \
  -H 'Content-Type: image/jpeg' \
  --data-binary @frame.jpg
```

The response includes `id`, `mime`, `size` and `expires_in`. Uploads expire after 24 hours. Delete one early with `DELETE /v1/assets/{id}`. The configured request limit also caps individual uploads, and the gateway supports four simultaneous uploads.

A native JSON media field accepts `{"asset_id":"…"}` in place of a data URL. Use `{"asset_id":"…","encoding":"base64"}` when a backend field expects base64 without the data-URL prefix. Qt resolves uploads for configured local workers.

| Worker | How to refer to uploads |
| --- | --- |
| MAGI-2 | Provide `first_frame` or `guide_audio` as an upload reference. For reference-conditioned generation, send an ordered `references` array with `image`, `video`, or `audio` per group. A video group can also supply `audio` or set `include_video_audio`. In the prompt, refer to groups by position as `ref_1`, `ref_2`, and so on. |
| Qwen and other multimodal chat workers | Use the model's native message content parts. For image chat, set `image_url.url` to an upload reference. For a worker accepting OpenAI audio parts, set `input_audio.data` to a reference with `"encoding":"base64"` and include the format it requires. |
| Flux and stable-diffusion.cpp image workers | For `/v1/images/edits`, use `image` for one image or `images` for an ordered list. Supply an optional `mask` the same way. Qt sends the worker a multipart request. On native `img2img` APIs, use references in the existing media fields, such as `init_images`. |
| Hunyuan3D, Pixal3D and TRELLIS.2 | Use an upload reference as `image`. Where the worker accepts `images`, send its ordered front, right, back and left views. |
| Calibrated Pixal3D | Use `views` with a calibrated views upload on `/v1/3d/calibrated-generations`. The gateway expects `application/vnd.qt.pixal3d-views+zip` for this input. |
| SUPRA-Tex | Use `bundle` with an aligned-observations upload on `/v1/3d/texturing`. The gateway expects `application/vnd.qt.supra-observations+zip` for this input. |
| VoxCPM2 | Use `reference_audio` for voice conditioning or `prompt_audio` plus `prompt_text` for continuation. The installed Qwen3-TTS CustomVoice checkpoint uses named voices. |

Worker capability and model-specific input constraints still apply. MAGI-2's quantized ROCm worker supports text-to-video, first-frame conditioning, guided audio, and ordered reference groups. The usable reference count, resolution and playback length on a single GPU depend on memory and render time.

## Generate audio

Plex advertises Stable Audio 3 Medium, Qwen3-TTS and VoxCPM2 through
`GET /v1/models`. Use the same bearer token for the catalog, uploads and jobs.
The [Sound Workshop](workbench-sdk.md#create-project-audio) uses these routes.

| Model | Endpoint | Request fields |
| --- | --- | --- |
| `stable-audio-3-medium` | `/v1/audio/sound-effects` | `prompt` (1–2,000 characters), optional `duration` (1–380 seconds for Medium, default 3), optional unsigned 32-bit `seed` |
| `qwen3-tts-1.7b` | `/v1/audio/speech` | `input` (1–4,096 characters), optional named `voice`, `language` and `instructions` |
| `voxcpm2` | `/v1/audio/speech` | `input` (1–4,096 characters), optional `instructions` and `reference_audio`, or `prompt_audio` paired with `prompt_text` |

These workers return WAV. Set `response_format` to `wav` or omit it. Use
`POST /v1/jobs` with the worker endpoint in `path` and its payload in
`request`. Poll the job and retrieve its WAV from the result route. Stable
Audio also accepts a synchronous request. The job endpoint is useful on the
Plex CPU worker, where a render can outlive a typical HTTP client timeout.
The gateway permits sound-effect jobs to run for up to 270 minutes. On Plex,
the worker decodes longer clips in overlapping tiles to limit peak memory.
Sound Lab uses the duration range advertised by the selected model.
[Stable Audio 3 model limits](https://github.com/Stability-AI/stable-audio-3#models)

## SUPRA-Tex worker

On the Plex host, provision a SUPRA-Tex checkout and its inference environment. Add a worker entry to `localModels.workers` using the same GPU group as the other workers that share its device. The bridge runs on loopback and exposes the existing-mesh texturing entry point through the authenticated qt gateway. These paths are examples for the operator's installation. [SUPRA-Tex setup](https://github.com/Supra-3D/SUPRA-Tex/blob/main/docs/quickstart.md)

```json
{
  "id": "supra-tex-bundle",
  "kind": "process",
  "port": 18197,
  "command": [
    "/srv/SUPRA-Tex/.venv/bin/python",
    "/srv/qt/examples/providers/supra-tex/worker.py",
    "--root", "/srv/SUPRA-Tex",
    "--port", "18197",
    "--model", "supra-tex-bundle",
    "--local-files-only"
  ],
  "readyPath": "/health",
  "log": "/srv/qt/log/supra-tex-bundle.log",
  "requestTimeoutSecs": 5450,
  "paths": ["/v1/3d/texturing"],
  "models": [{ "id": "supra-tex-bundle", "input": ["aligned_materials"], "output": ["3d"] }]
}
```

This configuration can sit alongside the existing Plex `supra-tex` model on `/v1/3d/generations`. Keep separate worker IDs, model IDs, ports and log paths, and use the same exclusive GPU group. Qt also recognizes an existing `supra-tex` configuration that already declares the typed texturing route.

Qt advertises the bundle contract for this route after the worker is configured and media uploads are enabled. The desktop's **Prepare observations** node creates the upload. The worker checks the archive and NPZ arrays, runs `texturing.py`, and returns the output as `model/gltf-binary`. [Workflow alignment handoff](ai-workflow-editor-design.md#prepare-aligned-observations)

Set `log` to a path writable by the gateway user. The worker inherits this stream for the texturing process, which prints the silhouette overlap and trusted pixel counts on its `Observation:` line. Keep that line and any projection warning when qualifying a reference asset. [SUPRA-Tex projection diagnostics](https://github.com/Supra-3D/SUPRA-Tex/blob/main/docs/texturing.md#completion-and-export)

On the installed Plex ROCm stack, the same camera and 4.2 million surface cells projected at 0.941 silhouette IoU on CPU and 0.385 on the GPU. Material sampling agreed across devices when supplied the same coordinates. The [Plex projection patch](../examples/providers/supra-tex/plex-projection.patch) moves the observation encoder's camera projection to CPU on ROCm and returns the resulting grid to the original device for material sampling. Check the patch against a staging copy of the installed SUPRA-Tex checkout with `patch --dry-run -d /path/to/staging-checkout -p1 < /srv/qt/examples/providers/supra-tex/plex-projection.patch`. After applying it to the staging copy, rerun the reference workflow and inspect the result before using that checkout in the live worker.

The same Plex stack returned incorrect dense projections at the decoded sparse material layer's 4.2 million by 64 input shape. The [Plex sparse-linear patch](../examples/providers/supra-tex/plex-sparse-linear.patch) groups ROCm sparse-feature projections into at most 32,768 rows. A device check matched the CPU projection in FP32 and within 0.002 in FP16 with those batches. Apply it to a staging checkout and verify the exported material against the reference before enabling a preset.

On Plex, use the bundle bridge with `--launcher /path/to/qt-supra-texturing` in place of the `--root` and `--local-files-only` arguments if the installed ROCm launcher owns the runtime and weight configuration. An executable wrapper can preserve the settings of the currently deployed worker.

```bash
#!/usr/bin/env bash
set -euo pipefail
exec "$HOME/ai-stack/inference/supra-tex/run.sh" \
  --texture-size 1024 --decimation-target 80000 "$@"
```

On the GPU host, `examples/providers/supra-tex/prepare.py` uses the installed SUPRA-Tex native Pixal3D geometry and material frontend to export a matched single-view observation set. Transfer the exported directory into the workflow project for the desktop preparation node. [Preparation command and artifacts](ai-workflow-editor-design.md#prepare-aligned-observations)

### Single-view preparation worker

For preparation inside the graph, provision the same frontend and add a second worker to `localModels.workers`. Use the same GPU group as other workers on its device so preparation and texturing can share the GPU. The model directory is `ckpts/ready` in the SUPRA-Tex checkout by default. [SUPRA-Tex frontend setup](https://github.com/Supra-3D/SUPRA-Tex/blob/main/docs/geometry.md)

Use `--prepared /path/to/ready` for a separate model directory. Before serving `/health`, the worker checks for the native Pixal3D entry point, the geometry pipeline config, and the MoGe2, Qwen base, and material model directories. The default foreground stage also requires the RMBG2 directory. Use `--use-input-alpha` for reference images with a supplied foreground mask. A completion-only installation needs the separate frontend models before it can serve preparation jobs.

```json
{
  "id": "supra-prepare",
  "kind": "process",
  "port": 18199,
  "command": [
    "/srv/SUPRA-Tex/.venv/bin/python",
    "/srv/qt/examples/providers/supra-tex/prepare.py",
    "--root", "/srv/SUPRA-Tex",
    "--serve"
  ],
  "readyPath": "/health",
  "requestTimeoutSecs": 5450,
  "paths": ["/v1/3d/observation-generations"],
  "models": [
    { "id": "supra-prepare", "input": ["image"], "output": ["3d", "aligned_materials"] }
  ]
}
```

Send an uploaded PNG, JPEG or WebP as `request.image` using its `asset_id` on the job API. The worker returns a typed ZIP with the preview GLB and a separate aligned-observations ZIP. Qt validates and stores both outputs before continuing the graph.

## Calibrated Pixal3D worker

Install Pixal3D and its inference dependencies on the Plex host. Keep both worker script directories from this checkout. Add the following entry to `localModels.workers` and give it the same GPU group as other workers on that device. [Pixal3D installation and inference](https://github.com/TencentARC/Pixal3D)

```json
{
  "id": "pixal3d-multiview",
  "kind": "process",
  "port": 18198,
  "command": [
    "/srv/Pixal3D/.venv/bin/python",
    "/srv/qt/examples/providers/pixal3d/worker.py",
    "--root", "/srv/Pixal3D",
    "--port", "18198"
  ],
  "readyPath": "/health",
  "requestTimeoutSecs": 5450,
  "paths": ["/v1/3d/calibrated-generations"],
  "models": [{ "id": "pixal3d-multiview", "input": ["calibrated_views"], "output": ["3d"] }]
}
```

Generate a record from a calibrated Pixal3D dataset. The first pose must be the canonical front view, and all linked images must use the same square PNG resolution.

```sh
python3 examples/providers/pixal3d/worker.py rig-record \
  --transforms /path/to/dataset/transforms.json \
  --output /path/to/project/prop.pixal3d-views.json
```

The gateway advertises this input once the configured worker claims the calibrated route and uploads are enabled. Qt packages the dataset with **Pack calibrated views**. The loopback bridge checks the archive and image fingerprints, stages the upstream dataset, and returns `model/gltf-binary`. With `--root` it invokes `inference_mv.py`. Use `--launcher /path/to/executable` in its place when the installation manages its own model paths, GPU runtime and GLB exporter. The launcher receives `--views_dir`, `--output`, and `--low_vram` when requested. Use the staged `transforms.json` for the camera poses. [Qt workflow import](ai-workflow-editor-design.md#import-calibrated-views)

The ai-stack Pixal3D runtime on Plex has its own local conditioning models and CPU exporter. To use that runtime, set the worker's `--launcher` to an executable wrapper and enable `--low-vram` in the worker configuration.

```bash
#!/usr/bin/env bash
set -euo pipefail
exec "$HOME/ai-stack/inference/pixal3d/run.sh" \
  /srv/qt/examples/providers/pixal3d/plex_calibrated.py "$@"
```

Supply views with foreground alpha or RGB views already matted onto black. The launcher preserves the frame's composition, uses the staged camera matrices and restores the exported mesh to Pixal3D's native Y-up frame. Both memory modes use the installed Plex worker's 1024 cascade.

## Run a model job

Send the model endpoint and its normal JSON request to `POST /v1/jobs`. Use this route for video or other long-running inference.

```sh
curl -fsS http://plex.local:4000/v1/jobs \
  -H "Authorization: Bearer $QT_SERVER_API_KEY" \
  -H 'Content-Type: application/json' \
  --data '{
    "path": "/v1/videos/generations",
    "request": {
      "model": "magi-2",
      "prompt": "The camera moves slowly over the scene. Use natural ambience.",
      "first_frame": {"asset_id": "UPLOAD_ID"},
      "seconds": 2,
      "steps": 4
    }
  }'
```

The response is `202 Accepted` with a job ID. Poll `GET /v1/jobs/{id}` for `queued`, `running`, `succeeded`, `failed` or `cancelled`. Use `GET /v1/jobs/{id}/result` for the worker response and `DELETE /v1/jobs/{id}` to cancel. Qt's existing scheduler still owns GPU access. A job's state is kept for one hour after completion and expires when the server restarts.

[Sand AI MAGI-2 inputs](https://github.com/SandAI-org/MAGI-2#references)
