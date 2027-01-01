# AI workflow editor

A project-owned workflow connects model jobs, prompt preparation, and asset processing on one canvas. Links carry typed values and define execution order. The position of a card affects the layout only.

## Authoring

- **Canvas.** Drag a node from the palette or drop project files to create typed inputs. A drop of several files groups the imported nodes into one undo step and shows errors for any rejected files. Drag node headers to arrange the graph. Pan and zoom in larger graphs. Use undo for authoring edits, including reconnecting a port.
- **Links.** Start from an output to highlight valid inputs. Clicking an output and then an input provides a keyboard-friendly equivalent. An output can feed several consumers. Each input takes one link unless its schema explicitly supports an ordered list. Show the current source before replacing an occupied input. Explain mismatched types, missing format or camera metadata, and cycles at the affected port. Offer a visible adapter when a conversion is available.
- **Properties.** Selecting a node opens its provider, model revision, parameters, input bindings and output schema. Selecting a link shows both endpoints, the declared type, and the last resolved asset from the selected run. Preview images, meshes, and material channels from the run record.
- **Runs.** Check the selected output's dependency graph before running it. Show queued, running, succeeded, failed, cancelled, and blocked states on the nodes. A failure blocks dependent nodes and leaves successful independent results available. Retry a failed branch using the successful inputs recorded in that run. Changing a parameter marks the affected outputs stale while retaining earlier runs for comparison.

For an image format mismatch Qt offers **Insert PNG conversion** in the link inspector when the source and destination support the conversion. This inserts a local normalization node and both links in a single undoable edit. The same node is available under **Add node → Convert image to PNG**.

## Model capabilities determine ports and properties

The palette offers a generic **Model** node alongside workflow inputs, templates, converters, and outputs. Task shortcuts such as **Generate image** and **Reconstruct 3D** prefill the model chooser and can be used in presets. A model node stores a connection profile, model ID, selected operation, and options. It uses the same canvas behavior across providers and tasks.

In **Add node**, **Generate image** opens the OpenRouter image chooser and **Reconstruct 3D** opens the Plex chooser for operations that turn images or calibrated views into a mesh. Select a model to preview its schema, then choose **Add model** to place it on the canvas. The generic **Model** node offers all supported provider choices.

The selected model **and operation** resolve to a versioned schema. The schema defines stable port IDs, display labels, direction, value types, formats, required or optional inputs, collection cardinality, and any conditions on port availability. It also defines editable parameters, defaults, and validation. For example, an edit-only image model can require one or more reference images while a model with an image-generation operation may expose only a text prompt. A model that returns an image and a caption exposes two independently linkable outputs. An ordered calibrated view set has a distinct type from a batch of unrelated images.

Build the schema from the connection's model catalog and the selected endpoint's capabilities, using the adapter to supply workflow semantics. OpenRouter's image catalog can describe references and limits. Plex exposes broad modalities and worker IDs, and its worker adapters supply details such as required camera metadata and which modes accept a view set. Use capabilities for the actual route and compatible provider endpoints. For capability-dependent routing, require a route that satisfies the node's schema. For unknown capabilities, show the catalog information as incomplete and require an adapter or a user-defined request/result schema before exposing typed ports. [OpenRouter image capabilities](https://openrouter.ai/docs/guides/overview/multimodal/image-generation) · [Plex gateway catalog shape](../crates/qt-server/src/gateway.rs)

When a model, operation, or port-affecting parameter changes:

1. Show the ports and settings for the proposed schema and identify affected bindings. Keep links when the port still has the same semantic ID and the full contract remains compatible. Recheck format, required metadata, and collection bounds even when the display type is the same.
2. Retain incompatible links in a repair state with both endpoints and the reason. Let the user reconnect, insert a compatible converter, remove the link, or switch back to restore it. Require new mandatory inputs to be bound. Restore compatible bindings only after checking type, cardinality, and cycles. A temporarily inactive prompt link can be restored when the prompt source switches back to Linked.
3. Commit the change as one undoable edit. Preserve model-specific settings when switching back, subject to the schema for that model. Mark affected downstream results stale and block only run targets whose active dependencies need repair. Each existing run retains the schema and parameters it used.

Save the resolved schema version with the node so the graph can reopen offline. Compare catalog changes with that saved schema and surface differences as a reviewable update. Credentials stay in the connection profile's credential store.

In **Live models**, **Incomplete capabilities** lists disabled Plex models and OpenRouter endpoints with the provider's advertised modalities and the missing contract details. Refresh the Plex catalog, look up the selected OpenRouter image model again, or reload the prompt writer's profile to compare its current contract with the saved node. **Review updated schema** opens the pending port and settings preview before any bindings change.

## Prompts are ordinary inputs

Each prompt input has one active source.

| Source | Authoring behavior |
| --- | --- |
| Literal | Edit text in the inspector. |
| Template | Select a saved template by stable ID and revision. Bind named tokens such as `{{inputs.subject}}` and `{{inputs.style}}` to declared workflow inputs or named text ports. Show the resolved prompt before submission and report missing values on their fields. |
| Linked | Connect a text output from any node, including a prompt writer. Show the source and the emitted text for the selected run. |

Keep templates declarative. Resolve placeholders once and treat inserted values as text. Use explicit adapters for extracting fields from structured model output. A prompt writer takes its own instruction and named context inputs, such as a brief, a style guide, and reference images supported by its provider. Its inspector shows the context that will be sent. The workflow supplies the context explicitly, and a prompt writer returns text for downstream nodes. The template renderer and the prompt writer can also appear in sequence when the writer's instructions need variables.

In Properties, select **Template** as the prompt source. Enter a template ID, revision and body, then choose **Save template revision** to publish the definition to the current project. Enter a new revision to change a saved body. **Choose saved template** lists the project's revisions. Applying one keeps this node's bindings for tokens that appear in the selected body and shows any new tokens that need a binding. Each workflow stores its selected body and bindings for offline reopening and run history.

### Live prompt writers

On a Model node, open **Live models → Load prompt writer models** and choose a configured OpenRouter, OpenAI API, or ChatGPT Codex profile. Select the writer model and apply the schema preview. The writer exposes **Prompt request**, optional **Asset brief** and **Style guide**, and **Reference image** when the selected model supports image inputs. Set **Writer instructions** and the output token limit in Properties. Connect **Composed prompt** to a downstream prompt input.

Qt sends one tool-free request with the writer instructions and explicitly bound context. The normal provider runtime supplies configured credentials and handles Codex sign-in refresh. Workflow run history retains the resolved inputs and the generated text. The workflow then passes that saved text along the output link.

## Example workflow

1. **Asset brief → Generate image.** Bind the brief directly, use a saved prompt template, or insert a **Prompt writer** with the brief and style guide as inputs. The image model produces a reference image.
2. **Generate image → Pixal3D.** The first preset uses Pixal3D's single-image mode. A turnaround preset can use **Generate multiview** to emit a calibrated view set with named views, camera data, and consistent framing. A tiled contact sheet needs an explicit split and calibration step before it can serve as multiview input. [Pixal3D inputs](https://github.com/TencentARC/Pixal3D)
3. **Generate image + Pixal3D → Prepare observations.** Reuse the same reference image alongside the mesh. The adapter prepares or verifies a matching camera and mesh scale, creates a foreground-aligned observation, and uses the SUPRA material frontend (or compatible supplied maps) for reference-view albedo and metallic/roughness/alpha. It emits one bundle so these assets stay paired. If the Pixal3D worker only returns a GLB, this stage needs a supported alignment path or a user-supplied matching camera before the next job can run. [SUPRA-Tex texturing inputs](https://github.com/Supra-3D/SUPRA-Tex/blob/main/docs/texturing.md)
4. **Prepare observations → SUPRA-Tex → PBR GLB.** Run the existing-mesh texturing entry point and publish the relightable GLB with base color, metallic, and roughness. Keep the original mesh alongside the export for comparison. Completion uses fixed geometry during inference, and SUPRA-Tex documents that final export can alter the topology and UV layout. [SUPRA-Tex export behavior](https://github.com/Supra-3D/SUPRA-Tex/blob/main/docs/texturing.md)

## Plex, OpenRouter, and ChatGPT

The first preset uses **ChatGPT for the brief → OpenRouter for image generation → Plex for 3D and PBR**. Qt owns the workflow and records the artifacts produced at each boundary.

| Node | Connection | Data handoff |
| --- | --- | --- |
| Asset brief | ChatGPT, with manual import into qt | Save the approved prompt as text. For unattended runs, supply an existing qt OpenAI Codex connection for text if qualified for this use, use an OpenAI API connection, or bind an OpenRouter text model to the same prompt port. |
| Generate image | OpenRouter | Send the approved prompt and any explicitly linked references through the dedicated Images API. Qt normalizes the inline result to PNG and retains it as a project asset. |
| Reconstruct and texture | Plex AI stack | Submit the reference PNG to the Pixal3D job, pair its original mesh with calibrated observations, and submit the prepared bundle to the Plex texturing worker. The original mesh, observation bundle, and PBR GLB are retained as separate run outputs. |

Use distinct connection profiles for the Plex gateway token, the OpenRouter key, and any OpenAI connection. ChatGPT sign-in for Codex and OpenAI API billing are separate paths. An imported ChatGPT image or a compatible Plex image worker can also feed the same typed reference-image port. [ChatGPT and API billing](https://help.openai.com/en/articles/9039756-managing-billing-for-chatgpt-and-the-api-platform) · [Codex sign-in](https://help.openai.com/en/articles/11369540-using-codex-with-your-chatgpt-plan) · [OpenRouter Images API](https://openrouter.ai/docs/guides/overview/multimodal/image-generation)

The workflow editor can reuse an enabled OpenAI-compatible connection with ID `plex` from Qt's global settings. `QT_MODEL_GATEWAY_URL` and `QT_SERVER_API_KEY` take precedence when set. If you edit the gateway address in the editor, enter the token for the new address.

The authenticated Plex catalog lists `pixal3d` and `supra-tex` on the deployed gateway. Pixal3D returns a GLB, and the installed SUPRA-Tex worker takes explicit camera, NPZ geometry and PNG material fields on `/v1/3d/generations`. The approved qualification deployment also lists `supra-tex-qualification` and `pixal3d-multiview`. The installed gateway lacks native typed bundle uploads, so the qualification runs used an isolated Qt bridge to forward the typed workflow inputs to Plex's synchronous routes. The deployed catalog still lacks `supra-prepare`. The upstream preparation frontend and its matching camera and material export still need qualification on that runtime. [Gateway media and jobs](model-gateway-media.md)

### Prepare aligned observations

For preparation inside the graph, load the Plex catalog and select the advertised **supra-prepare** operation. Link the source image to **Reference image**. Use **Reconstructed mesh** to retain or preview the untextured reconstruction, and link **Aligned observations** to the separate SUPRA-Tex texturing node. The preparation receipt binds both outputs to the submitted image, so a texturing retry can reuse the saved bundle. [Plex single-view preparation worker](model-gateway-media.md#single-view-preparation-worker)

Add **Prepare observations** in the workflow palette. Link the exact reference image and reconstructed GLB used for the calibration, the aligned single-view `geometry.npz` containing vertices and faces, the RGBA foreground observation, RGB albedo and metallic/roughness/alpha PNGs, and a project `.alignment.json` record. The camera must describe the supplied geometry in the same coordinate frame and scale. A reconstruction worker that only returns a GLB needs a separate alignment export before its mesh is ready for this step. [SUPRA-Tex input contract](https://github.com/Supra-3D/SUPRA-Tex/blob/main/docs/texturing.md)

With the SUPRA-Tex environment provisioned, run the [Qt preparation command](../examples/providers/supra-tex/prepare.py) to generate the matched inputs from one reference image. It invokes the upstream frontend that runs native Pixal3D geometry, canonical camera estimation, and material prediction. For RGB inputs prepare RMBG-2 as part of the upstream model setup. Use `--use-input-alpha` for an image with a prepared foreground mask in its alpha channel. Run this in the installed inference environment on the GPU host. [SUPRA-Tex geometry setup](https://github.com/Supra-3D/SUPRA-Tex/blob/main/docs/geometry.md)

```sh
/srv/SUPRA-Tex/.venv/bin/python examples/providers/supra-tex/prepare.py \
  --root /srv/SUPRA-Tex \
  --input /path/to/reference.png \
  --output /path/to/project/observations
```

Import the seven files from the new output directory into the workflow. The reference is a byte-for-byte copy of the source. `geometry.npz` holds the canonical vertices and faces for texturing, and `reconstruction.glb` is an untextured Y-up preview of the same mesh. The camera record contains the final calibration returned by the geometry frontend and binds the files by fingerprint. Keep the original reconstruction and the PBR export as separate run artifacts.

For an existing aligned capture, create the record after calibrating the geometry and exporting the maps. The command records the camera and fingerprints of the six supplied inputs.

```sh
python examples/providers/supra-tex/worker.py alignment-record \
  --camera camera.json --reference reference.png --mesh reconstructed.glb \
  --geometry geometry.npz --condition condition_rgba.png --albedo albedo.png \
  --mra mra.png --output prop.alignment.json
```

Qt rejects a different image, mesh, geometry export or material map. It checks the recorded camera ranges, the NPZ member names and the PNG dimensions and pixel formats. The saved bundle carries the camera and same-input evidence for retries. Select the Plex **SUPRA-Tex** model after loading the gateway catalog, then connect **Aligned observations** to its bundle input. The fingerprints verify that both stages use the recorded inputs. Evaluate geometric alignment on the calibrated asset and in the texturing worker log. [Plex worker setup](model-gateway-media.md#supra-tex-worker)

## qt integration

- The desktop canvas can borrow selection, persisted positions, zoom, and rendering patterns from [GraphView](../crates/qt-app/src/graph.rs). Workflow node schemas and execution edges belong to an editable workflow document. The current [workspace graph](../crates/qt-runtime/src/workspace_graph.rs) supplies navigation views over project sources.
- Resolve node schemas, validate bindings, and translate provider requests in the UI-agnostic layer. Start with a DAG and a small set of versioned adapters that can resolve schemas from provider catalogs. Keep authoring and run orchestration usable through the same core contract from the desktop and future headless clients.
- Use the shared [Model Gateway client](../crates/qt-core/src/model_gateway.rs) for asset uploads, job submission, polling, cancellation, and results. Save completed assets and a run manifest in durable project storage before passing them onward. Gateway upload references expire after 24 hours and completed jobs expire sooner, so use gateway handles for transport and durable project references for workflow state. The manifest records source asset versions, resolved prompts, template and adapter versions, job IDs and statuses without persisting credentials. [Gateway media and jobs](model-gateway-media.md)
- First ship authoring, validation, and one fixture-backed end-to-end run. Then wire one real image generator, single-view Pixal3D, and the SUPRA-Tex existing-mesh adapter. Qualify camera alignment and export on one reference asset before exposing a general preset. Add calibrated turnaround support once the single-view handoff works.

### Desktop fixture

Open **qt → AI workflows…** inside a project. **Add node → Fixture example** creates a brief, a prompt template, an image node, and a target output. Save the workflow, then select the output and choose **Run selected**. The generated test image, resolved prompt, and run history are available in Properties.

Properties can display retained artifacts from a node, link, or recorded run input. **Preview mesh** opens an orbitable view of a GLB's geometry. Drag to orbit and use the zoom buttons to fit the object. The channel picker shows embedded base color, alpha, metallic, roughness, occlusion, normal and emissive maps where present, alongside their material factors. **Preview observations** shows the foreground, albedo and the individual metallic, roughness and alpha channels from the retained observation bundle. [glTF material channel definitions](https://registry.khronos.org/glTF/specs/2.0/glTF-2.0.html)

Select an attempt under **Runs** to inspect its recorded inputs and operation in Properties. **Recorded operation** shows the schema and parameter values used for that attempt. The run and node controls let you copy the attempt ID and, when available, the provider job ID. While a Plex node runs, **Copy active job ID** becomes available as soon as the gateway accepts the submission.

To use live models, select a model node and open **Live models** in Properties. **Load OpenRouter image catalog** lists image models. Selecting one looks up its routable endpoints, and selecting an endpoint previews its exact ports and settings. An OpenRouter image run uses the configured qt provider key and pins the selected endpoint. The adapter saves one normalized PNG. **Load Plex models** uses the gateway URL and token fields. The supported single-view workers accept one saved image and return a GLB. Both adapters check the saved schema against the current catalog before dispatching work. Clicking **Run selected** with a live OpenRouter node may incur provider usage.

The single-view reference handoff passed through the staged Plex worker. Its projection diagnostic reached 0.941 silhouette IoU and admitted 379,196 of 397,279 trusted pixels. The retained PBR export reproduced the red dome and metallic base in the reference camera. A separate calibrated Pixal3D run returned a mesh from four measured views. The visible prop aligned across those views and the reconstruction added a connected base plane. The existing inline Plex API was reached through an isolated typed Qt gateway for both checks.

### Qualify the live single-view handoff

1. Load an OpenRouter image endpoint in Qt and confirm the authorized Plex catalog offers the `supra-prepare` and `supra-tex-bundle` models from the sample worker configuration. Configure the texturing worker's log on Plex. [Plex worker configuration](model-gateway-media.md#supra-tex-worker)
2. For a single reference, use an approved brief with a simple foreground silhouette and distinct material regions. Connect the saved **Image** to **Reference image**, then connect **Aligned observations** to the texturing node. Run the texturing output and keep the run manifest, source PNG, original reconstruction, aligned observations and final GLB.
3. During the qualification run, record the new `Observation:` line in the Plex texturing log alongside the run ID. Check the reported silhouette IoU and trusted pixel counts. Investigate projection warnings before qualifying the handoff. SUPRA-Tex warns at IoU below 0.90. In Qt, compare the retained reference and observations with the original mesh, then inspect the final GLB's base color, metallic and roughness channels. [SUPRA-Tex projection diagnostics](https://github.com/Supra-3D/SUPRA-Tex/blob/main/docs/texturing.md#completion-and-export)
4. Qualify the calibrated Pixal3D operation separately on a matching calibrated view record and its images before authoring a turnaround preset.

### Import calibrated views

In **Add node → Calibrated turnaround**, load the Plex catalog and select an operation that advertises a calibrated view bundle input and a GLB output. **Add preset** connects **Pack calibrated views** to the selected model and adds a mesh output. The three nodes and two links are one undoable edit.

Use **Add node → Pack calibrated views** for a manually assembled calibrated workflow. Drop the project’s `.pixal3d-views.json` record and its 2–8 square PNGs onto the canvas. Link the record to **Calibration record** and each PNG to **Calibrated PNG images**. The adapter uses the record's order and matches each PNG by its SHA-256 fingerprint. Each frame supplies a name, horizontal field of view in radians and a right-handed Z-up camera-to-world transform. The first frame uses Pixal3D's canonical front pose. The record also supplies the mesh scale. [Pixal3D calibrated inference contract](https://github.com/TencentARC/Pixal3D/blob/master/inference_mv.py)

Load the Plex catalog, apply its advertised calibrated Pixal3D operation to a model node and connect **Calibrated views**. The worker passes staged images and transforms to Pixal3D and returns a GLB. Create the record from an existing calibrated dataset with the gateway's `rig-record` command. [Calibrated Pixal3D worker setup](model-gateway-media.md#calibrated-pixal3d-worker)

## Acceptance criteria

- A saved workflow reopens with the same positions, stable links, and prompt bindings.
- Switching between image models retains a compatible image link while adding or removing reference and caption ports as declared. Switching a reconstruction model from a single image to a calibrated view set retains a compatible mesh output link and flags the old image input. Switching back restores the old binding if it still validates.
- A catalog refresh or a model switch preserves the schemas recorded by completed runs. A workflow can reopen with its saved schema when its catalog is offline.
- Authoring can switch between all three prompt sources. A run shows the exact resolved text and explicitly bound context used for that attempt.
- Invalid links and missing inputs identify the failing port before any dependent job is sent. The PBR node requires a compatible aligned bundle.
- One saved reference image feeds both Pixal3D and the preparation node. A retry after a PBR failure reuses the recorded image and mesh, including after temporary gateway references expire.
