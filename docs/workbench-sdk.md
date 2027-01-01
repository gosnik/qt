# QT workspace SDK 1.0

QT loads project packages independently of Pi extensions. Project files cannot opt into code execution. Inspect the source, verify the package digest against the copy you reviewed and grant access to each project explicitly.

## Novelist in the desktop

**qt → Workspace packages → Review bundled Novelist…** installs the
bundled archive for inspection. Review the requested grants, source and digest
before activation. Activation enables that digest for the installation and
selects it in the current project. Other projects already pinned to that
digest can load it again. The packaged source is the same as the
[Novelist example](../examples/workbenches/novelist/). See the
[writing guide](novels.md) for the workflow.

## Build and activate a local example

Build the app and CLI before packaging. These commands assume Bash and a checkout in the current directory. Replace the project path with a local folder you want to use.

```sh
cargo build -p qt-app -p qt-cli
cli="$PWD/target/debug/qt-cli"
package=$(mktemp -d)/novelist.wspkg
hash=$("$cli" workbench pack examples/workbenches/novelist "$package")
"$cli" workbench inspect "$package"
"$cli" workbench install "$package" "$hash"
"$cli" workbench enable "$hash"
cd /path/to/project
"$cli" workbench activate "$hash" graph.story.read layout.compose manuscript.ui
"$cli" workbench status
```

Open **qt → Workspace packages → Reload project packages** in an already open project. Select **Novelist** in the layout menu. This adds a view of saved relationships from `story/notes.json`, alongside the editor, Timeline, Canvas, Manuscript and Assistant. Existing Markdown files can be added from Explorer. The project remains the unit of organization.

For **Development**, package [the development example](../examples/workbenches/development/) and grant `graph.calls.read layout.compose`. The code graph reads the current project index. To refresh the index, select Develop tools and use the Index panel’s rescan operation. Each package layout preserves its own dock arrangement. Picking a layout leaves the current tool profile alone.

## Compose local project tools

Use the same pack, install, enable and activate steps for each example below, granting only the listed permission for each package. Each entry calls `sdk::surface(id, title, kind)` in its `surfaces` array and declares the qualified ID in `exports.views`. The host accepts one active owner per surface kind.

| Example | Kind | Project grant | Dock |
|---|---|---|---|
| [Robotics](../examples/workbenches/robotics/) | `simulation` | `simulation.ui` | Adjust two joint angles or play a local planar simulation and inspect the tip coordinates. |
| [Research](../examples/workbenches/research/) | `reference` | `reference.ui` | Read an open document alongside the editor and pin exact passages. |
| [Automation](../examples/workbenches/automation/) | `workers` | `workers.ui` | Inspect project launch counts and the current thread’s persistent workers, tasks and errors. |

Activate Development alongside these packages. Reload packages and choose **Combined** or **Open together** in the Portfolio inspector. [The initial arrangement](workspace-examples/mixed-active.png) places the worker monitor below the editor and the simulation and reference below the code graph. The Panels menu can also open each view individually. Existing layouts keep their splits. Reopening Combined adds missing contributions to the focused dock.

In **Source reference**, choose a document to read. Select a passage in the main editor and choose **Pin selection**. **Evidence** holds up to 32 links per reference view. Each records the editor’s project-relative path, directional character range and SHA-256 of the full buffer, including unsaved edits. A link returns to that selection only when the matching revision is open. Reopen closed files through Explorer. Changed text requires a fresh pin. Remove obsolete links in the Evidence menu. Links live in the local layout and survive removing and reinstalling a package with the same ID.

These grants place host-rendered tools. Rhai receives no document text, device access, worker data or execution controls. The local simulation uses the desktop’s Bevy viewport independently of the native and Wasm computation examples.

## Prepare a video release

Pack, inspect, install and enable [YouTube Publisher](../examples/workbenches/publisher/) as above. Activate this specific digest with `qt-cli workbench activate "$hash" publisher.ui`. Use **qt → Workspace packages → Reload project packages**, then **Layout picker → Show panel → YouTube Publisher**. This package is independent of Novelist. It registers a host-rendered panel.

```rhai
sdk::surface("example.youtube.publisher.episodes", "YouTube Publisher", "publisher")
```

The grant allows local review. The host owns the [episode queue](youtube-publisher-plan.md#episode-queue) and keeps per-episode approvals and upload jobs separate. The host reads the selected project files and runs FFprobe and FFmpeg on a worker. The Rhai package receives no transcript, media, credentials or release record. This grant confers no upload authority. The host offers [private transfer](youtube-publisher-plan.md#private-transfer-and-recovery) after a separate channel connection and release-specific approval. There is no Rhai upload primitive. See the [local workflow and fixture](youtube-publisher-plan.md#review-an-episode-in-qt).

## Create project audio

Pack, inspect, install and enable [Sound Workshop](../examples/workbenches/sound/)
using the local example steps above. Activate the package in the intended
project with `qt-cli workbench activate "$hash" sound.ui`. Reload project
packages and choose **Layout picker → Show panel → Sound Workshop**.

| Workspace | Tools |
| --- | --- |
| Sound Lab | Describe a sound effect, set its duration and optionally reuse a seed. Preview or export the rendered WAV. |
| Voice Studio | Save character profiles in the project cast. Choose a Qwen3-TTS voice and language, or use VoxCPM2 with delivery instructions, optional reference audio, and optional continuation audio paired with its transcript. |
| Sound Builder | Combine WAV layers with timing, level and stereo placement. |
| Audio Editor | Inspect a waveform and export a trimmed, faded, gain-adjusted or loudness-normalized copy. |
| Soundscape Designer | Arrange repeating layers for ambient beds. |
| Spatial Lab | Place a source relative to a listener and audition its stereo rendering. |
| Asset Library | Import, rename, search and audition WAV files in the project's `sounds/` folder. Reuse them in the editing workspaces. |

Sound Lab and Voice Studio use the configured Plex connection or the
`QT_MODEL_GATEWAY_URL` and `QT_SERVER_API_KEY` environment overrides. Select
**Load models** to refresh the gateway catalog. Rendering uses background jobs,
with cancellation and recovery by job ID. Local processing and playback use
`ffmpeg` and `ffplay` on PATH. The `sound.ui` grant registers the host panel.
The desktop handles the connection, renders and local files. [Audio API contract](model-gateway-media.md#generate-audio)

## Inspect a stored workflow

The [Revision example](../sdk/revision-workflow.md) registers
`sdk::surface("example.revision.workflow.inspect", "Revision workflow", "workflow")`
under its existing `plugin.storage` grant. The host validates the active
package and dependency pins and reads only its own committed snapshot.
The [typed projection](../crates/qt-extensions/src/workbench/workflow.rs)
supports eight runs of sixteen steps each. A step may depend on earlier
steps in the same run. Missing or repeated inputs invalidate the graph.
The visible dock checks for changes on a background worker. It never runs
a package command or stores the snapshot in the layout.

## Inspect runs and reviews

Pack, inspect, install and enable [Execution Timeline](../examples/workbenches/timeline/) using the steps above. Run `qt-cli workbench activate "$hash" activity.ui` in the project. This grant is independent of Automation. In an open project use **qt → Workspace packages → Reload project packages**, then **Layout picker → Show panel → Execution timeline**. You can dock it beside the editor in Combined.

```rhai
sdk::surface("example.timeline.workbench.executions", "Execution timeline", "execution")
```

Use **All**, **Live**, **Reviews** or **Issues** to narrow the tracks. Issues includes failed and interrupted runs and excludes cancellations. Tab to **Inspect latest**, **Older** or **Newer** and press Enter to inspect a record. Follow a linked parent or review without leaving the editor. The zoom buttons center on the selected start when available. The arrows move half a window and **Fit** restores the range. **Open thread** visits the session’s Activity page. It does not seek to a historical turn. Use **Back** to return to the editor.

The host reads local journal times in UTC for this project. Each journal retains up to 128 transitions across the agent home. Live leases can outlast their start records. An unpaired end appears as a point, and a reversed clock gives no duration. A **Closed** review can include a rejection. The timeline has no tool-level timing or external service history. With `--no-session` there is no activity feed.

The grant allows placement of a read-only host view. Rhai receives no transcripts, prompts, proposed edits or tool payloads. Layouts retain the dock position. Filters, range and selection are temporary. The view uses the existing journals without duplicating them.

## Preview an open 3D asset

Pack and install [Game Development](../examples/workbenches/game/) using the local example steps above. Activate its digest in the project with `qt-cli workbench activate "$hash" mesh.ui`. This package registers the host’s `mesh` surface. The grant allows a panel to be placed in a local project. It supplies no document, filesystem or rendering handles to Rhai.

1. Save [Headland](workspace-examples/headland.obj) in the project or use your own text OBJ. Open it in Explorer.
2. Choose **Layout picker → Show panel → 3D preview**. Pick an open OBJ from the dropdown. You can switch the editor to code or another open asset while keeping the preview pinned.
3. Drag to orbit, scroll over the mesh to zoom, choose **Fit** to keep the angle and restore framing, or **Reset** for the initial view. Dock the panel like any other view. **Combined** can also place it beside other package contributions.
4. Edit the source buffer to refresh the mesh. Errors identify malformed faces and vertices. A closed source must be reopened through Explorer. Restoring a saved panel never authorizes a new file read.

The preview supports static Wavefront positions, optional vertex RGB values from 0 to 1 and convex planar faces with 3–32 corners. Positive and relative position indices refer to preceding vertices. Triangulate concave and nonplanar surfaces before opening them. QT uses flat shading, a perspective camera and a depth-tested mesh. UVs, supplied normals, external material libraries, textures, groups and animation are outside this preview. Limits are 4 MiB, 131,072 positions and 65,536 triangles. Parsing runs on a worker. Only the project-relative source path and camera settings persist in the panel state.

## Receive live joint telemetry

The [Joint Telemetry example](../examples/workbenches/telemetry/) is independent of the local Robotics simulation. Pack, verify, install and enable it as above. Activate the digest with `qt-cli workbench activate "$hash" telemetry.read` in the intended project. It registers a single `telemetry` surface. Open **Layout picker → Show panel → Joint telemetry → Start listening**. Use **Copy setup** to pass the temporary port and stream key to a trusted local sender. Anyone with that setup on the machine can submit samples while this listener is open. Stop the listener before sharing the clipboard or switching senders.

The host accepts one UTF-8 JSON object per IPv4 UDP datagram on `127.0.0.1`, up to 512 bytes. Include only the issued `stream` string, an increasing unsigned 64-bit integer `sequence`, and finite `shoulder` and `elbow` angles in degrees from −180 to 180. Each packet describes the entire pose. QT counts skipped sequence numbers after the first accepted packet and rejects unknown fields, malformed values, foreign streams and late or duplicate samples. Restart listening to reset the sequence.

Save this Python 3 example as `send_pose.py`, run `python3 send_pose.py` and paste the setup when prompted. It sends 200 samples over about ten seconds.

```python
import json, math, socket, time

setup = json.loads(input("Paste Copy setup JSON: "))
with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as out:
    for i in range(200):
        sample = dict(stream=setup["stream"], sequence=i,
                      shoulder=60 * math.sin(i / 20), elbow=75 * math.cos(i / 12))
        out.sendto(json.dumps(sample).encode(), ("127.0.0.1", setup["port"]))
        time.sleep(0.05)
```

**Pose** draws the latest sample in the Bevy viewport. **Trend** shows up to eight seconds of displayed updates, with breaks at detected gaps. Hover a point to inspect it. The receiver drains at most 128 packets per batch, checks project and package leases and publishes only the newest snapshot. It waits 50 ms between active batches and 200 ms when waiting or stale. This display can skip intermediate values. After two seconds without a fresh sample, QT labels the last reading stale.

**Stop**, hiding the tab, leaving the workspace or reloading packages clears the stream. Changing the project activation generation or disabling the package or its dependencies ends reception at the next check. Each start verifies the pinned packages and issues a new key. Reopening a layout never starts a listener. No sample, endpoint or key is written to the layout or passed to a script or agent. QT sends no device commands.

## Review an upgrade

From the target project, run `qt-cli workbench review SHA256` on an installed candidate. Inspect the entry and imported sources, assets, requested permissions and differences from the active selection. QT discovers the imports without evaluating the package. The publisher field is a claim from the manifest.

For generated code, set `generated = true` under `[plugin]`. Packages carrying that declaration and upgrades changing active permissions require the displayed `review_key`. After inspection, append `--reviewed KEY` to the activation or provider selection, after any scopes. The key binds the package digest, project, active pins and generation. A different project or intervening activation requires fresh review. It records an explicit acknowledgment, with no additional permissions. It cannot establish who authored the script or whether someone inspected it. Native code still requires explicit trust.

## Use a graph

Drag a card to position it. Shift-click, Ctrl-click on Linux or Windows, or Cmd-click on macOS toggles cards in the selection. Drag a selected card to move the entire group. Drag the background to pan and scroll to zoom. Use **Fit** to frame the cards or **Auto-arrange** to lay out related cards from left to right. **Undo layout** restores the previous positions and camera until the graph is refreshed or closed. Arrow keys select a node and Enter opens its source when one is available.

Positions belong to this view in the current project. QT restores the primary selection on restart. Visible graphs follow newly published code indexes and disk revisions observed by the open story notebook. Use **Refresh** after changes to a closed notebook. Unsaved editor changes stay private to the draft. Moving a card does not edit those sources. The current projection caps a graph at 80 nodes and 160 links and labels partial results.

Open **qt → Workspace packages** to compare the saved selection with the loaded generation. **Refresh status** reads the locks and verifies files without running scripts. Expand a script name to read it, or **Provenance and projects** for its pinned digest and other local projects selecting it. The publisher label comes from the manifest. Verify signatures independently. Missing files and disabled versions remain visible. Safe mode leaves the saved selection available for inspection. **Reload project packages** applies the current selection.

Use **qt → Workspace packages → Review previous activation** to inspect the previous digests and grants. Restoring a previous set replaces the project's active selection. Reload after CLI updates to review the current generation. A previous native provider needs explicit trust again through the CLI.

## Contract and lifecycle

- [The Novelist manifest](../examples/workbenches/novelist/plugin.toml) specifies the SDK range, entry, requested scopes and namespaced exports. The host accepts stored ZIP archives up to 64 MiB, 4,096 entries, 16 MiB per file and 128 MiB expanded. Review scripts in the source directory before packing. Public distribution requires an independently authenticated digest or a trusted signature. The CLI pins SHA-256. The library also verifies detached Ed25519 signatures over the complete archive.
- `activate()` returns a map with optional `views`, `surfaces`, `actions`, `activities` and `layouts`. Use `sdk::graph(id, title, source)` with `calls` or `story`. A layout supplies its ID, title, graph export ID and a list of host panel names or qualified surface IDs. Graph data stays in the native host. Scripts receive no editor object, filesystem, network, ECS or GPU handles. Dynamic evaluation is disabled. Use a literal package-relative import such as `import "views.rhai" as views;` in the [Novelist entry](../examples/workbenches/novelist/init.rhai). The static resolver accepts up to four verified modules in the same package, each limited to 128 KiB, with a separate 128 KiB entry limit. Cycles, missing files and traversal fail activation. The sandbox bounds operations, call depth, strings, arrays, maps and registration counts.
- An activity descriptor is declared in `activities` as a plain map: `id`, `title`, `overview`, `tone` (`"prose"` or `"compact"`), `navigator`, `surface`, `context`, `create`, `layouts`, `review` and `extensions`. IDs must be package-namespaced and end in `.activity`; `surface` is `Editor`, an owned graph, or an owned host surface. `create` accepts the ID of an owned `new_scene` action or the host token `new_draft`; layouts are owned declarations or built-in presets. Text labels are bounded and extensions are lowercase. `Prose` is intended for Novelist narrative navigation; `Compact` is the default for software and robotics. Activities add no grants and receive no document or execution handles.
- Install and enable each dependency, then activate it for this project before its dependants. Active versions and hashes are pinned. A candidate set must pass dependency resolution, permission checks and registration before the project selection changes. A failed upgrade leaves the last selection intact. `qt-cli workbench rollback` restores a previous compatible set. Native trust must be given explicitly again.
- `qt-cli workbench revoke PLUGIN_ID` removes a project grant and clears rollback history. `qt-cli workbench disable SHA256` disables a package globally. Reload the desktop project packages after CLI changes. If a selected package becomes unavailable, QT retains the saved selection and dock state. Unrelated packages continue to load. Dependent packages show a Blocked badge and the reason. Repair or enable the missing package and choose **Reload project packages** to restore the views. Set `QT_SAFE_MODE=1` before launching to skip workspace package activation.
- The agent home contains `workbenches/packages/<sha256>`, `workbenches/enabled.json`, and `workbenches/projects/<project-id>.json`. Project layout and view state live separately in `layouts/egui`. A new package digest requires a new approval.

## Filtering draft headings

The stock Novelist package keeps its original permissions. A package that owns
the Outline surface and action can additionally request `document.navigation`
alongside `manuscript.ui`. Review the new grant before activating that version.
The grant cannot be combined with storage or provider commands.

Choose **Outline → Headings → Filter headings**. The disclosure names the
package before **Run filter** passes it the first page. **Next** and **Previous**
send only the requested page. **All headings** returns to the ordinary outline.
Changing the draft or switching documents discards the results.

Implement `fn navigation_page(input)` in the registration script. Its sole
input field `labels` contains up to 128 active Markdown heading titles, including
unsaved edits. The host normalizes whitespace and appends an ellipsis after
256 Unicode scalar values for long titles. Return an array of unique zero-based
positions within this page in the desired order. An empty array hides every
heading on this page. Invalid replies discard the entire result.

For example, the [sample filter](../sdk/fixtures/navigation-page.rhai) lists
chapter headings in reverse order. Labels may repeat. Positions distinguish
identical titles and reset on each page. Only QT holds the corresponding
selection ranges, source path and draft revision. Selecting a result rechecks
the package and resolves the original range in the same open draft. The script
has no general file reader, jump or edit operation through this API.

## Host-rendered manuscript contributions

Novelist 1.1 adds two optional arrays to the registration result. Both use
the `manuscript.ui` project grant. Each ID must be in the package namespace.

| Rhai declaration | Manifest export | Supported kinds |
|---|---|---|
| `sdk::surface(id, title, kind)` in `surfaces` | `exports.views` | `manuscript`, `timeline`, `canvas` |
| `sdk::action(id, title, kind)` in `actions` | `exports.commands` | `link_scene`, `new_scene`, `chapters`, `versions`, `story_bible`, `editions`, `story_context`, `writer_style`, `research`, `branches`, `preview`, `publishing`, `publish` |

In **Story Memory → State changes → Load state changes**, select a saved passage and choose **Extract from selection**. Choose a character by ID when the story bible has a cast. For additional evidence, select one entity or an approved relationship. Staging records the selected entry’s fingerprint or the relationship and both endpoints. Only the author review shows these references. Changes to the evidence block approval and remove affected decisions and their successors from new context previews. Reload to see which reference changed. Existing proposals without references retain their original scope. The character picker uses `@ID` in both proposals and previews. A narrator entered as `@ID` also binds to that character. Plain narrator names remain independent. Free-form viewpoints remain available for manuscripts without a cast.

Open **Story Memory → State changes → Load state changes → History** to compare two ledger revisions. Set **From** to zero for the beginning of the ledger. **Compare saved state** shows the events after From through To, including approvals and dismissals that were later undone. **Evidence now** checks pending and approved decisions against the saved manuscript and notebook at the time of comparison. **Library links** identifies entries with missing or changed reader decisions. These checks always use the current saved files, even for an earlier interval. Run the comparison again after editing a source. Reload the ledger if another window has recorded a decision.

To review an edited scene, save it and use **Story Memory → State changes → Compare saved passages**. Select a snapshot from **Manuscript → Versions**. Step through changed lines, open the saved source, and choose **Propose change**. Edit the value, choose the audience and reveal, then **Keep in queue**. Cancel to discard the local queue, or stage up to 64 independent proposals together. Review each decision separately. Each property and audience pair can appear once per batch. Deleted lines remain visible for comparison. For changed lines over 4 KiB or scenes over 2 MiB or 50,000 lines, use a smaller saved selection.

Comparison requires both the `versions` and `story_context` actions under the same live package selection. QT rechecks the saved scene and the chosen baseline before staging and approval. Retain the snapshot until review is complete. After approval, audience projections rely on the current scene evidence. Old prose and the comparison queue stay outside the model request.

In **Story Memory → Author library**, use **Depends on reader decisions** when adding a summary or an exact prose example. Each selected decision adds its own reveal boundary and those of its predecessors. An earlier explicit reveal is rejected. The author library retains stale entries for review. A new approval, even of the same proposal, has a distinct revision. Use **Revise** to review replacement dependencies and preserve the old approval in private history. The host checks saved evidence with `memory_library::source_issues` and commits with `memory_library::revise` under the existing Story Context grant. Older records default to empty history. Ordinary saves cannot rewrite history. Reload the library after external changes. Decisions made in this dock refresh its list automatically.

When a linear Reader or Character request includes **Disclosed facts**, the same active package must also contribute `story_bible` under `manuscript.ui`. The host validates this before preparing and dispatching the request and before accepting results. A package with only `story_context` can still review working prose and manage ledger decisions. Local freshness checks on references in approved ledger decisions, summaries or examples stay with Story Context. They confer no right to retrieve other notebook facts.

The host checks the live `story_context` grant for state proposals and decisions. The package receives no direct ledger access. The Versions action snapshots only `.qt/novelist/story-ledger.json` and `.qt/novelist/story-memory-library.json` from this private directory and binds them to manuscript and notebook digests. It never copies arbitrary package state. The ledger is excluded from reader exports.

Novelist 1.7 contributes the `outline` surface (`example.novelist.workbench.outline`) and the `outline` action (`example.novelist.workbench.show_outline`). Register both from the same package alongside Manuscript under the existing `manuscript.ui` grant. Choose **Outline** in a Markdown editor or **Layout picker → Show panel → Outline**. Up and Down move through headings, and Enter selects the complete heading in the original buffer. The dock follows unsaved changes. It can be rearranged and reopened using the same surface ID. The host handles Markdown and navigation locally. Rhai never receives the draft. Older pins retain their previous views until explicitly upgraded. See [Outline behavior and verification](novelist-manuscript-outline.md#breakwater-verification).

Novelist 1.6 registers the `story_memory` surface at `example.novelist.workbench.story_memory`. Its package must also register the `story_context` action and Manuscript surface with `manuscript.ui`. The dock and its source links share the project’s author library and context preview. **Layout picker → Show panel → Story Memory** opens the registered tab. A saved layout preserves the qualified slot when a package becomes unavailable. Packages that contribute only the action retain the floating context window.

Novelist 1.5 registers `story_context` under `manuscript.ui`. Open **Prepare story context** in the editor or Manuscript panel. Choose Continue, Line edit or Continuity. The preview takes your selection, or the current working draft if nothing is selected, and local author rules from `style.md` when present in linear Reader scope. A named Character or Narrator omits author rules and Writer Style. Continuity requires exact passage citations. Check **Exact provider request** before sending. Each request is isolated from chat, with no tools. A response stays a suggestion.

The same host action supports **Style** and **Pacing**. Both are reader-only
and omit automatic author rules, facts and private state. Style allows
approved examples and requires a live Writer Style grant when guidance is
selected. Pacing allows summaries. Earlier reader passages can be added
through the existing search and expansion checks. The host replays the
preview at completion and validates up to five findings against section 1
and any cited supporting section. Neither role grants script or model tools.

Saved route context requires Story Context, Preview and Branches from
the same package. Disclosed facts and all character route requests additionally require Story Bible. The
host checks these grants at preview, expansion, send and reply. It replays
the selected checkpoint under the manuscript lock and binds the path,
rendered prose, traversed rules and editor input to the reviewed request.
The checkpoint name, raw conditions and source paths stay local. This
adds no permission to read project files from scripts. [Author workflow](novels.md#write-from-a-saved-reader-route).

Use `Options.active` for a live reader visit or `Options.route` for a
checkpoint. Set `Options.shared_with` to compare with a second, saved
arrival. Keep the visit lifetime token only until the reader moves.
Both paths must replay against the same snapshot and end at the editor
passage. `Preview.divergent` is local inspection data. Send only the
reviewed request and discard replies after navigation or source changes.

For one Reader path, `Preview::incoming_event(section)` returns an
optional `Expansion` with `Evidence::Transition { from, to }`. The
section index is zero-based and visit numbers start at one. Pass the
link and original preview to `Request::expand` for review. The host
replays the pinned path and appends only the preceding rendered ending
and traversed choice. It supplies a Markdown span only for matching
original prose. Shared and character views have no incoming event links.
This action uses the existing route grants and adds no provider tool.

For one route with `Task::Plan` and `Audience::Author`, the host also
requires Story Bible. `Preview::planning_sources` lists local candidates.
Pass a zero-based candidate index to `Preview::planning_expansion` and
use `Request::expand` to append that source. The link identifies a
thread or an effective relationship change at one arrival. To remove an
addition use `Request::remove_planning_source` with the zero-based
**preview section** index. All operations replay the pinned projection.
Only selected sections enter the [reviewed plan](novels.md#plan-with-private-route-sources).
The picker does not expose project data to scripts or add model tools.

For `Audience::Character` on a route, the host projects notebook
`known_by` entries over completed visits only. Character requests accept
Continue, Line edit and Continuity. They exclude choice labels, earlier
passages, expansion and search. Only the working text and explicitly
enabled knowledge enter the request sections.

The host uses `Request::save_preview` and `Request::reopen_preview`
under the existing Story Context, viewpoint, route and Writer Style
checks. A local record in `.qt/novelist/task-previews/` contains a schema
number, digests and up to 48 numbered expansion steps. Paths and scope
come from the current editor and controls. The host verifies both the
initial and expanded projections, including local provenance omitted
from the provider request. No script receives a record or a new file
capability. Saved checks are disposable and stay outside manuscript
history, alternates and exports. Restoring a manuscript requires fresh
verification against the restored state.

Schema 2 adds task kind, required access flags, and project-bound hashes
of known input paths and file revisions. Schema 1 still reopens. A scan
uses the host’s Quick Open inventory (up to 10,000 entries), open documents,
manuscript scenes and known metadata. It never reads a path supplied by
a record. Keep route, thread and Writer Style access tied to the same
live package lease. Missing grants restrict the report. Scans check up to
512 directory entries and 16 MiB of records, with a 128 MiB input budget
and up to 3,072 dependencies per task. Unknown, partial and unreadable
inputs require individual review. The scan runs outside the manuscript
lock. Exact replay under the lock remains mandatory on reopen.

For an optional Reader evidence check, inspect `Preview::evidence_check`
with `EVIDENCE_SYSTEM`. The isolated request includes the public projection
and up to 48 one-based offers. The model can return `{"decision":"keep"}`
or `{"decision":"request","id":1,"reason":"Check the arrival."}`.
`Request::resolve_evidence` rebuilds the same preview under the snapshot
lock and resolves one offered passage or incoming choice. No path, range,
private planning entry or extra field is accepted. Verify the revised
preview separately before dispatch. No tool or new package grant is added.

In a linear **Reader** preview, open a section and choose **Preview source passage**. An earlier scene can supply up to 700 Unicode characters. A state link shows its cited text, a whole-scene reference shows the opening, and a quoted example or passage shows adjacent prose. Review the added section, its character range and the updated estimate before choosing **Send reviewed context**. Preparing a fresh preview removes the additions. The host uses `Preview::expansion` and `Request::expand` to resolve links against the reviewed request. The provider has no source retrieval tool.

For a linear manuscript use **Author library** to stage source-linked scene, chapter, act or novel summaries and exact saved examples. Choose a reveal scene if the information should become available later. Approving library changes persists them in `.qt/novelist/story-memory-library.json`. Earlier reader scenes remain eligible for exact passage search. A selection or unsaved draft excludes the rest of the active scene from retrieved memory. Character scope uses approved notebook knowledge and excludes general reader summaries, examples and passage search. Use Reader preview for branching routes.

The host checks grants and model selection at dispatch and completion. Turning on Writer Style also requires the `writer_style` action on the same active pin. Keep supporting sources saved and up to date. The input estimate charges one token per serialized UTF-8 byte plus 512 framing tokens and reserves configured output separately. A request that cannot fit its working text and required rules is refused. Expand a section and select **Exclude and revise preview**, then prepare a new preview. Use **Restore excluded sections** to reconsider omitted material. Open an example’s source to select its exact passage in the editor. If approved style evidence has changed, review it again or turn off Writer Style before continuing.

For optional **Semantic search**, register a local embedding GGUF under `llama.models` with `supportsEmbeddings` enabled. Enable `llama.embeddings.enabled` and `memory.retrieval.denseEnabled`, then set `memory.retrieval.embeddingModel` to that model ID. Use pooling and retrieval prefixes appropriate for the model. Restart after changing configuration. This search works independently of background memory capture. The `--no-memory` option disables the embedding path.

Enter a query in **Search earlier passages**, check **Semantic search** and choose **Review search sources**. Verify the local model, prefixed query and eligible text before choosing **Approve local search**. QT considers up to 128 unique, nonempty earlier lines of at most 1,024 UTF-8 bytes each, starting with the nearest earlier scene. The index exists only in memory for this request. [Select related passages](workspace-examples/semantic-selection.png) from up to eight ranked candidates and choose **Preview selected passages**. Exact matches remain separate. Review the [final request](workspace-examples/semantic-preview.png) and remove unwanted sections before sending. Only the selected supporting prose and other included sections enter the writing request. The search terms, file paths and model vectors stay local. Only reader scope supports semantic retrieval. On saved or live arrivals the host searches earlier rendered visits. Shared routes intersect the two prefixes before indexing in stable scene order. No choice labels enter the shared corpus. A variant carries its rendered text without an original-file anchor. The host checks route grants again after embedding and binds each ranking to its route revisions. Search sessions cannot be saved.

Novelist 1.4 registers `writer_style` under the same reviewed grant. Open **Analyze writer style** on Markdown or use **Manuscript → Writing assistance → Writer Style**. Choose an excerpt, the saved file or a saved scene. The host measures samples locally and keeps the text in the analysis session. Optional model analysis uses a separate exact preview with no tools or chat history. Review the cited observations before adding them to Preserve or Avoid. **Approve and save** stores notes and evidence in `.qt/novelist/writer-style.json`. After reopening a project, follow a cited finding to select its source passage. The profile stores hashes and character positions for the citation. Ambiguous or outdated quotes require a fresh analysis. The fiction assistant loads approved guidance on opening **Review selection** and warns about changed evidence. **Prepare with Writer Style** checks the revision again before adding the guidance to an unsent draft. Send rechecks the profile, evidence status and package grant. Line editing and continuation are separate unsent tasks with the same scope. Reader preview can explicitly include the approved revision in dialogue, pacing and adaptation reviews. The route preview shows the included notes. Unstyled reviews and continuity checks retain their original payloads.

Novelist 1.3 adds `branches` for story structure, `preview` for reading and
route review, and `publishing` for interactive export and inert import.
[Static Twee export](novels.md#export-an-editable-twee-story) uses this same
host action. The host validates the saved reader projection and refuses
unsupported effects before creating a new file. Scripts receive no extra
filesystem authority.
Review the new digest before activating it. These declarations expose
host controls under the same `manuscript.ui` grant. Rhai cannot submit
requests or run imports. The host verifies the grant and saved route both
before dispatch and after a provider reply. It releases leases during the
network wait. Reader packages remain part of `editions`.

Open **Manuscript → Reader preview → Visit history** after starting or resuming a route. **Earlier** and **Later** inspect choices, discoveries and relationship changes without moving the reader. **Back** actually removes the last step. The inspector uses the loaded snapshot. Restart or resume to see graph edits. New branching checkpoints carry revision fingerprints for entry discoveries and each traversed decision, including requirements, effects and destination discoveries. Resume reports the first affected choice when these rules change. Reordering options, editing prose or revising an unchosen option leaves the checkpoint usable. History shows available alternatives under the loaded rules. A legacy checkpoint can only verify eligibility today. Resume it and save under a new name to pin those rules. Use `Reader::resume` for an editable route. `ReadingRoute::load_checkpoint` is a detached record for validated reads and publication.

The host exposes `ReadingRoute::history(&reader)` as ordered `RouteVisit` values. Arrival effects are in application order, followed by available actions and the optional chosen action for that occurrence. The inspector limits history to 4,096 visits, 100,000 graph choices and effective changes combined, 64 KiB of text per visit and 4 MiB of cached text and titles per route. Open source checks the scene path and saved prose against the preview, then verifies the editor read again before selecting the file. These limits leave ordinary traversal and checkpoint storage unchanged.

**Learn from corrections** uses the existing Writer Style action. The
host checks the live package grant for capture, comparison, counting and
approval. A pin binds a project document session and the unchanged text
around a selection. Each draft and accepted passage is limited to 32 KiB.
The local comparison retains the latest contribution from up to 16 paths.
It lists up to 64 recurring changes with at least two occurrences and at
most 256 combined bytes per change. Approval checks the edited documents
and expected profile revision, then appends the author’s short note and
source citations. Scripts receive no draft, edits or file access.

**Reader preview → Passage contract · author** and **Compare paths · author** require both Preview and Branches from the same package. Load a scene’s contract, add optional guidance or rules and choose **Save and check**. Point of view, tone and objective are notes for human review. Enter flag IDs separated by commas. Required entry flags are checked after the incoming choice and before this visit’s discoveries. Forbidden flags must be absent at scene end, and outcomes must be present then. Expected choices are exact labels, one per line, that should be available on arrival. Earlier and Later step through repeat visits. A failed check leaves the story playable.

Each contract is keyed by scene ID. Saving checks the saved manuscript and the private store revision. Discard edits and reload if another editor changed the contract. Restart preview after a manuscript change. Contracts stay local to the manuscript and its history, outside reader publications and provider requests.

**Playtests · author** uses the existing Preview and Branches grants. The
host checks the saved reader snapshot and reads passage contracts under the
book lock before running the three local policies. The author inspector holds
visit evidence and assertion results in memory. Policies select among offered
exits without reading author instructions. No additional script access to
private files, publication data or model tools is granted.

Manual and sampled contract checks trace the most recent acquisition
and any subsequent loss on the exact path. The evidence counts against
the existing report budget. Story days, repeated passages and flag history
remain local to author inspection and add no provider fields.

Path coverage uses the same immutable preview and lease as the local runs.
The existing navigation search projects state onto conditions that affect
available exits. It does not certify prose, author contracts or the complete
set of possible reading histories. Reports budget gap details and example
routes separately at 1 MiB each with a 4 KiB allowance per route.

**Model reader · author** requires Preview and Branches on the same live
Novelist binding. The host rechecks the saved book, graph and prose before
dispatch and before accepting the result. A separate in-memory cursor
advances from an exact current-visit quotation and a validated one-based
offered index. A terminal turn requires a null choice. Model input is a
strict projection of rendered visits and choice labels. No script receives
the request, credentials, route snapshot or model tools. The host enforces
64 visits, 32 KiB of JSON input and 8 KiB of reply text per turn.

Style route reviews require Preview and Writer Style at preparation,
dispatch and acceptance, even when the profile is omitted. Narrative uses
Preview alone. Use `RouteReview::system()` with `prompt()` to select the
correct response schema. The host verifies the earlier and later citations
and any approved guidance quotation. `local_style()` is inspector-only.
Neither comparative mode accepts replacement prose.

**Story threads · author** requires Preview, Branches and Story Bible
on one live package lease. The host stores up to 512 private plans in
`.qt/novelist/story-threads.json` (2 MiB total). Each arrival binds a
prefix of scene IDs and chosen labels, with separate revision evidence
for the rendered prose and traversed rules. Confirmation records preserve
the original anchors. The book lock protects revision checks and atomic
writes. A board cannot authorize writes on another path or project.
Choice plans use the optional `consequences` field of a schema 1 plan.
Each of the four notes is limited to 1 KiB. A payoff and at least one note
are required. The host replays the incoming action and its effective state
changes. Entry visits and linear Continue steps cannot create choice plans.
Reading a board creates no thread file. No script access is added.

With Story Context on the same lease, `Reader::story_threads_with_decisions`
offers eligible linear Reader approvals through the setup visit.
`ThreadPlan::decision` holds an optional `DecisionRef`. The save rechecks
the offer set, including approval and predecessor revisions. Existing
`story_threads` callers can continue using unlinked records. Without
decision access, linked plans remain historical and cannot accept beats.
Branching boards supply no linear decisions. Request the thread portion of
`Review::compare_in_scope` only with all four contributions active.
Ordinary `compare_revisions` omits private thread data.

`ThreadAction::Relink` requires the pinned decision board at the original
linear setup visit. The host resolves the proposed Reader revision again
and requires a stale existing link. The private record retains the
original plan and appends each replacement with the previous beat and
confirmation counts. The latest approved reference drives impact
checks. Earlier beats require a new `Confirm` at each affected visit.
A confirmation made before the replacement cannot satisfy that check.

**Route fact · author** requires Preview, Branches and Story Bible on one live package lease. Both review and approval replay the route locally. Approval checks the project, manuscript, graph and notebook revision under the book lock. The host records `route_condition` with the flag, absence test, scene, original or alternate rendering and its revision. A missing, malformed or stale condition record cannot supply route evidence. Existing notes without a condition keep their original disclosure rules. [Author workflow](novels.md#route-facts).

**Conditional prose · author** uses the same pair of registered actions as passage contracts. The host validates two arrivals at the same scene, one with and one without the selected discovery. It replays both under the book lock before writing the approved passage into the story graph. Approval and removal require a fresh package lease. The original editor buffer and scene file stay intact. [Author workflow and public data](novels.md#conditional-prose).

To compare two arrivals, save a route at a branching scene, then reach the same scene by another path. Open **Reader preview → Compare paths · author**, list the saved routes and choose the checkpoint. Expand either path to trace its visits. The inspector separates shared state, path-specific values and conflicting relationships. It shows up to eight entries per group at once. Enter a character name or `@ID` to change which approved facts appear. Flags and relationships remain author information. The comparison stays local and independent of **Viewpoint and review**.

`Reader::convergence` replays both routes under one snapshot lock. Limits include 4,096 visits per route, 100,000 rule and choice checks, 4,096 combined state entries, a 4 MiB notebook and 2 MiB of disclosed evidence. Oversized comparisons fail explicitly. Ordinary traversal remains available.

Novelist 1.2 adds `story_bible` and `editions`. A project pinned to 1.1
keeps its current tools until the author reviews and activates the new digest.
The notebook and edition workers use the manuscript lock and verify the saved
book against the open revision. Notebook writes also compare the original
JSON before replacement. Feedback decisions check the saved scene and comment
again. Inputs and outputs stay within the project. Rhai receives none of the
content. Drafting an excerpt in Assistant is a host action independent of
these declarations.

Use `Explorer`, `Editor`, `Assistant` and `Threads` for host panels. For writing
panels, list the exact ID declared by the same package in `surfaces`, such as
`example.novelist.workbench.canvas`. A saved package tab and its state stay
bound to that ID while the provider is unavailable. A different package that
offers a canvas cannot take over its slot. Graph-only SDK 1.0 layouts can
still load, with old unqualified writing panel requests ignored.

The host renders these contributions using the existing manuscript components.
Legacy Manuscript, Timeline and Canvas dock identifiers retain their geometry
and resolve by surface kind. Only one package can supply the manuscript actions.
It must also supply the manuscript surface. These declarations cannot be
combined with storage commands or a native or Wasm command provider in the
same package. Other packages can coexist in the same project.

The SDK supplies a fixed set of user-invoked operations. No script receives
manuscript bytes, file handles, arbitrary write access or assistant tools.
Before executing an author operation on a worker, QT checks its action kind,
project identity, activation generation, enabled digest and grants, and holds
project and package leases through completion. Reloading updates the dock
after an external change. Older graph-only Novelist selections require a
reviewed upgrade to supply the new surfaces.

## Script execution limits

The desktop and CLI admit up to four script workers per host and reject
excess requests. Import discovery uses a fresh process. For registration,
migration and commands, a worker can reuse the compiled entry script only
for the same project, activation generation, package, dependency pins, SDK,
source, modules and grants. Each call gets fresh variables and evaluates
its modules again. Workers retire after 16 calls or 15 seconds idle. No
compiled code is written to disk. Set `QT_SCRIPT_TIMINGS=1` to report cache
hits and elapsed microseconds on stderr.

Workers receive a cleared environment. Private pipes carry framed requests
up to 4 MiB and replies up to 64 KiB. The host checks exports, grants and
returned data before publication. There are no automatic callbacks or event
subscriptions. Failed or cancelled calls discard the worker without retry.

The default deadline is ten seconds per call. Set `QT_SCRIPT_TIMEOUT_MS`
between 1 and 10000 to tighten it. Linux also caps address space at 1 GiB,
CPU time at up to eight seconds per call (whole-second resolution) and file
size at 65,537 bytes, and disables core dumps.

Windows workers join an unnamed, single-process job before reading the
first request. The job limits committed memory to 1 GiB and user CPU time
to eight seconds for a component or 128 seconds for the lifetime of a
reusable script worker. The parent enforces the per-call wall deadline.
A host job that prevents nested assignment will cause worker startup to
fail. Package staging flushes each file before publishing the sibling
directory with a write-through move that excludes replacement.

macOS workers install CPU, file and core limits and arm a 1 GiB cumulative
Rust allocation budget. Allocations, zeroed allocations and the full new
size of reallocations count toward this budget. Releasing memory does not
replenish a worker's allowance. Budget exhaustion can terminate the worker.
The host rejects a failed invocation and discards the worker. This guard
does not cap native mappings, stack memory or total process RSS. Wasm
guest memory also has a separate Wasmtime store limit. The [native worker checks](workspace-engine-e0.md#e560-installed-component-workers)
passed on Windows x64 and macOS arm64. Equivalent total process memory
containment on macOS remains an open release requirement.

Embedding hosts must call `script_worker::initialize` with startup arguments
before normal application initialization and keep its guard alive until
shutdown. On macOS the binary must install
`qt_extensions::workbench::worker_heap::WorkerHeap` as its global allocator.
It delegates to System without charging the desktop or CLI host. The
worker checks the installation before accepting guest input.

The Linux storage conformance script also checks worker cache hits, timeout
recovery, rejected imports, recursion, operation and allocation limits. A
failed call must leave the previous storage value and revision intact.

## Stateful Rhai commands

Package [Bookmarks](../examples/workbenches/bookmarks/) using the same install and enable steps. Run these commands from the project you want to use.

```sh
"$cli" workbench activate "$hash" plugin.storage
"$cli" workbench invoke example.bookmarks.template '{}'
"$cli" workbench invoke example.bookmarks.list '{}'
"$cli" workbench invoke example.bookmarks.save '{"revision":0,"bookmark":{"name":"Opening","target":"draft.md"}}'
```

A manifest can list up to 16 distinct package-relative files in `[assets]`, such as `note = "assets/note.md"`. The host supplies verified UTF-8 strings in `ctx.assets`. Each text file is limited to 8 KiB, with a total of 16 KiB after JSON string encoding. Package inspection, installation and startup reject missing or invalid references. No project filesystem access is granted.

The first revision is zero. Read the current revision again before each subsequent save. The example stores a reference. It cannot open the target file.

Declare a positive `plugin.state_schema`, the `plugin.storage` scope and namespaced `exports.commands`. The host passes `run(ctx)` the command, JSON input, current revision and this package's state object. Return `#{result: value}` for a read. A write also returns the complete replacement `state` and `expected_revision`. The host checks project identity, pinned package, generation, permission and revision before publishing. CLI replies contain the resulting revision and result. An invalid request, stale write or invalid response leaves the active state unchanged.

For a schema upgrade, implement `migrate_state(ctx)` with `ctx.from`, `ctx.to` and `ctx.state`. Return the replacement object. The host stages migration after checking registration. A schema-changing rollback restores the previous snapshot and advances the revision. Same-schema updates keep current data. Revocation stops access and keeps data in the agent home. The project selection points to files under `workbenches/data/<project-id>/`. Up to 32 namespaces retain three slots each, capped at 32 KiB per snapshot including pretty JSON formatting. The third slot permits a staged replacement without overwriting either live or rollback data.

Run `bash sdk/check-storage.sh` for the Linux two-project example. The [v1.0 compatibility fixture](../sdk/fixtures/v1.0-development/) preserves the earlier script-only API. Keep it independent from the current examples when adding SDK features.

For a complete workflow, the [revision checklist](../sdk/revision-workflow.md) binds explicit review steps to a caller-supplied artifact ID and revision. Each step is a fresh invocation and persists only after validation. It supports cancellation and bounded terminal cleanup. It cannot read a file or launch an agent.

## Provider conformance

The [provider fixture](../examples/providers/kinematics/) uses a two-link arm. The command `example.kinematics.forward` accepts two positive lengths and two joint angles in radians. The reply contains the endpoint coordinates. The Rhai entry produces a capability request. The host validates its scope and exact schema before invoking the selected implementation. No fallback occurs on failure.

On Linux x86-64, install the Rust wasm32-unknown-unknown target and a C compiler. Run `sdk/check-providers.sh` from this checkout. It first rejects drift between the reviewed [native ABI contract](../sdk/native/qt_native_provider_v1.json), [generated v1 header](../sdk/native/qt_native_provider.h) and Rust host declarations, then builds the host, generates a component using [the shared WIT world](../sdk/wit/workspace-provider.wit), builds the C example against the header, and tests both implementations in an isolated agent home. It checks absolute error below 1e-12 for the reference pose, denied access, revocation and ABI mismatch. See the [native ABI notes](../sdk/native/README.md) before changing v1.

`qt-cli workbench select SHA256 wasm compute.kinematics` selects the component. The native alternative requires `--trust-native` in place of `wasm`. **Native providers execute with the permissions of the QT process.** Only trust binaries you have independently verified. The current provider command runs in a fresh CLI process. The native library stays loaded through process exit. Wasm gets a fresh store with fuel and memory limits, no WASI and no blob grants. The v1 example supports this single pure calculation contract.

## Inspect interrupted computations

Run `qt-cli workbench jobs` from the project to inspect the most recent provider calls. QT keeps up to 64 records under `workbenches/jobs/<project-id>.json`. They contain request IDs, activation generations, package and implementation digests, backend, input digest and outcome. Arguments and results stay out of the journal. Each project allows one CLI computation at a time. Inspection reports a busy project while the computation holds the lease.

If the process exits during a call, the next inspection or invocation marks that request interrupted and quarantines the implementation digest for this project. Inspect the binary and the recorded provenance before using `qt-cli workbench acknowledge REQUEST_ID`. Acknowledgment releases the quarantine without replaying the request. Unacknowledged interruptions survive history rotation. Revoking a grant remains available in safe mode.

The Linux `sdk/check-providers.sh` harness also compiles the [ABI layout probe](../sdk/native/abi_layout.c) and [fault fixture](../sdk/native/conformance_provider.c) with the installed C compiler. It compares field offsets, alignment, sizes and status codes against Rust and checks reply handling, cancellation before and during invocation, and instance destruction.

Run `sdk/check-wasm-limits.sh` for the Linux Wasm fault fixtures. Each uses the same Rhai command. The host must report a controlled failure for an unbounded loop, excess memory growth, more than 64 SDK calls, a guest trap and a reply exceeding 64 KiB. The script also checks rejection of an ambient import during component encoding, cancels an executing guest and verifies that a healthy invocation still works. The two-second execution deadline starts after component compilation. A separate worker handles compilation and execution. The parent accepts components up to 4 MiB and stops the worker after ten seconds or on cancellation. Set `QT_WASM_TIMEOUT_MS` to a value between 1 and 10000 to tighten the deadline. Linux also caps the worker at 1 GiB of address space, eight CPU seconds and a 64 KiB payload plus one framing byte. The worker inherits no agent environment. Operating system resource caps on other platforms remain unverified.

After the Linux SDK checks, run `python3 sdk/measure-providers.py` to compare the complete CLI paths. Each sample includes package verification, startup, transport, computation and job history. No provider instance is reused.

On Linux, add `--rss` to run separate memory probes with GNU time. Each
probe reports the highest resident memory of an individual process in the
waited-for tree. It does not add the CLI and its worker together.

Run `bash sdk/measure-boundaries.sh` in a trusted Linux checkout to build and
load the local kinematics examples. The ignored tests measure cold and
cached script registration, model batches, provider startup and warm calls
at two input sizes. Production isolation stays unchanged. See the
[measurement conditions and results](workspace-engine-e0.md#e518-script-and-provider-boundaries).

An invocation holds shared leases on its project activation and package digest until the result is recorded. A conflicting activation, rollback, revocation or disable request returns a busy error. Wait for the provider to exit and retry the change. Other projects can still invoke the same package. The operating system releases leases when the CLI process exits.

## Prepare a carousel

The [Instagram Author example](../examples/workbenches/instagram/) requests `instagram.ui` for a host-rendered `instagram` surface. Follow the [local carousel guide](instagram-author-plan.md#local-carousel-in-qt). This grant is independent of Publisher and cannot stage or publish media. [Optional copy assistance](instagram-author-plan.md#optional-copy-assistance) uses the host conversation’s isolated completion path after exact request review. The host runs dispatch and response checks through `Binding::with_current_draft` with a shared package and project lease, releasing it before network waits. The package receives no provider credentials, response body or callable model API.

The same Publisher surface includes [Script & shots and Final-cut review](youtube-authoring-plan.md#local-manual-workflow). The host can [match saved beats to timed cues](youtube-authoring-plan.md#match-beats-to-cut) locally under the same grant. Only selected changes enter the editable script. The [multi-cue workflow](youtube-authoring-plan.md#beats-spanning-several-captions) preserves the existing single-cue format and adds an optional inclusive end index to longer beats. Their host record is independent of upload approval. Copying approved timing only edits the current chapter draft.


### Activity selection in the desktop

Choose an activity from Navigator or search its title with Ctrl K. Opening a file selects a matching extension. Selecting a registered main view restores its activity. Layouts remain editable per project. **qt → Writing tools** contains the Novelist activation route in prose workspaces. Open **Package details** there to inspect installations. Other activities use **qt → Workspace packages**.

Use `kind: "software"` for Files and Symbols or `kind: "novel"` for Story, World and scene context. Both require `surface: "Editor"`. The original pinned Development and Novelist activity IDs retain their adapters. Other descriptors default to `custom`. Changing a heading to “Story” or choosing warmer typography cannot turn a custom tool into a manuscript editor.

Optional `navigator_view`, `inspector_view` and `overview_view` name a graph or surface from the same registration. Each adds a button with the view’s registered title in Navigator, Companion → Context or Overview. Opening the destination focuses its existing dock tab. If there is no tab, the desktop opens it in the editor group. These actions neither create another graph instance nor execute a command. For example, a Development activity can expose its existing graph with these fields in its Rhai map.

```rhai
kind: "software",
surface: "Editor",
navigator_view: "example.development.workbench.calls",
inspector_view: "example.development.workbench.calls",
overview_view: "example.development.workbench.calls",
```

Activity selection and assistant scope are saved independently. When migrating old layouts, QT preserves a prior Write restriction if no explicit assistant choice exists. A later activity or layout change cannot remove it. Selecting an ambiguous graph preserves the current activity. A recovered document respects the saved activity until the user selects a different document.

The current host provides the Files and Symbols, Story and World, and local arm adapters. A registration can name a graph or surface it owns and contribute labels, overview text and layout preferences. It cannot inject arbitrary egui widgets, grant tools or send hardware commands. The desktop recognizes the plain draft and registered new scene creation actions. Additional action types need a host adapter. The prose tone supplies a serif option, more spacing, a warmer page in either theme and quiet writing. Compact preserves denser controls.
