# QT desktop restoration plan

Use the [checked-in functionality audit](desktop-parity-audit.md) as the inventory of old user actions. The behavioral reference is Git commit `5d69156`. The worker's live checklist and previously verified results are in [Desktop port status](../PLAN.md#desktop-port-status). Start with P1, then run P2 on a real draft. P3–P5 cover the rest of the audit. Packaging checks in P5 apply as soon as there is an early Novelist release candidate.

## P1. Restore chat context and finish the cleaner agent log

| Task | Work and completion evidence |
|---|---|
| P1a · Send the referenced file | Trace normal desktop Send, Steer and Follow up from the composer. Reuse the existing extension input hook and file-argument policy in their checked-in order. A handled input ends there. For a transformed input, expand the transformed text in the current project, preserve explicit images and surface file diagnostics. Keep startup attachments single-counted and preserve the context limits of selection-only writing and remote projects. [Checked-in regression and reproduction](desktop-parity-audit.md#evidence-and-bounds) · [Core file processing](../crates/qt-core/src/input.rs) |
| P1a · Verify the request | Put a unique marker in a temporary project file and **type** its mention. Inspect the actual loopback provider POST. Require the marker once in the applicable user turn for ordinary Send, Steer and Follow up. Exercise a quoted path, an image, a missing file or person mention, an extension that transforms input, and one that handles it without a request. Switch projects with a same-named file and prove only the selected project's contents travel. Compare a startup attachment and an excerpt-only writing review to guard their established scope. Record narrow request assertions and the candidate build. |
| P1b · Finish the log | Build on the existing right-aligned prompt, left-aligned prose, single-line successful reads, fork, history paging and tested call/result pairing. Compare the exact [Lighthouse exchange](workspace-examples/parity-audit/agent-log.jsonl) with the [GPUI reference on the left](workspace-examples/parity-audit/agent-log-comparison.png). Keep failures, pending approvals, running output and compact edit diffs visible. Make disclosure keyboard-accessible, preserve accessible speaker/status names, and keep long paths and full output accessible. Consolidate redundant chat headings. Check the local file/line jump, including the visible editor selection. |
| P1b · Verify the view | Run [the transcript verifier](../sdk/check-assistant-transcript.py) on an isolated display. Reuse the recorded Develop live/reopen results at 1× and 2×. Complete outstanding live/reopened Compose/Novel runs at wide and 360–400 px chat widths, keyboard disclosure, long path and accessibility checks. Record which scale, state and layout each capture covers. One routine successful read should fit on a single collapsed row. Its output must remain reachable without a mouse. Preserve the separate transcript media backlog in P3. |

**Exit.** The worker can show what the model received and what the user saw. A rendered mention, a core unit test, or a mock-up alone cannot close P1.

## P2. Restore and verify Novelist on existing drafts

**Working copies.** Use the existing two-scene project in `target/redesign/project-first`. Its manifest links `Breakwater.md` (The last crossing) and `Fog.md`. For historical versions, relationships and feedback use `target/spatial/legacy-coast`, a saved **Legacy Coast** book with two manuscript scenes, two exported reader editions, a prior alternate, a snapshot and an editorial inbox. Copy each entire directory, including hidden history, to a fresh temporary directory before opening QT. Record the starting manuscript, notebook, edition and version IDs and hashes. Compare source hashes afterwards. Use a temporary agent home and an isolated display.

Both paths are existing local QA projects under ignored build output. If they are absent on another machine, start from the [existing Breakwater prose fixture](../crates/qt-novel/tests/fixtures/outline-breakwater.md), link its copy through Novelist and prepare a second scene, snapshot, alternate and edition using supported actions. Mark this as a reconstructed book. For legacy import coverage retain a run on an actual old-format saved book. Record any arc, plan or choice added to a working copy as test setup.

| Order | Author's task | Verify through the desktop |
|---|---|---|
| P2a | **Edit an alternate and compare a saved version.** | From Versions open a named alternate as an independent editable project. Change and save a sentence, restart and reopen both books. Verify the named alternate reopens with the edit and the main manuscript remains byte-identical. In the main working copy save a version, edit one sentence and use Compare to identify the exact removed/added lines and scene. Verify comparison leaves the active text alone. Exercise an unsaved edit and restore/recovery separately. |
| P2b | **Review a suggested rewrite.** | Select existing Breakwater prose. Return two independent changes with a local assistant fixture. Accept one, reject one, undo the acceptance and compare exact text and selection. Change the underlying draft before applying another suggestion and verify stale text cannot overwrite the writer's edit. |
| P2c | **Return feedback from a reader edition.** | On the reader side open the published edition, add a comment anchored to a scene/quote and export the exchange. On the author side import it, open its source, address or dismiss it, reopen it and restart. Verify the edition, anchor and status. Try a duplicate and a mismatched edition. Confirm the export contains the intended reader material. |
| P2d | **Update an existing story notebook and branching manuscript.** | Open existing note, entity and relationship records. Reveal/approve a prior note, edit a link and review across the book. Create/update a scene plan, global arc beat and global thread, then find them in outline/profile/character and research reports after reopening. Confirm route records keep their own scope. In a regular branching book see start, endings and labeled choices together, edit and follow a choice from its map. Rename a multi-scene chapter and verify order and IDs survive. Check current-route export against the old outcome. |
| P2e | **Draft day to day and guard existing formats.** | Toggle typewriter scrolling and check today's word delta against the saved daily target before and after editing/restart. Check focus, width, writing presets, live outline and source jump on Breakwater. Separately select Signal Gate on Bracken Pier's passage map, edit, play from there, publish/play in stock Twine and reimport. Run the established SugarCube stateful-story regression. [Harlowe qualification](novelist-harlowe-plan.md) · [SugarCube qualification](novelist-sugarcube-roundtrip.md) |

**Exit.** Track each row as working, blocked at a named control, or retested after a fix. Preserve evidence of the initial failure and the successful retry on the same draft revision. Use a desktop capture plus the appropriate disk/edition/route comparison. The early Novelist release decision should name outstanding author-facing gaps.

### Existing-draft baseline before fixes

- **P2a, desktop.** On a copy of the two-scene Breakwater/Fog book, created a named alternate and a snapshot. The alternate appeared as a label with no Open control. After changing Breakwater, Compare correctly listed `Changed: scene-001` but offered no added or removed lines. Linux build SHA-256 `601f86c5f0adb3b05b4db667a3008e754fde9b08231a65d0d3bbfecd89e0f454`. [Version comparison on the edited scene](workspace-examples/parity-audit/breakwater-version-compare.png)
- **P2c, desktop.** The copied Legacy Coast book loaded its addressed comment against scene-002, line 1. Editions exposed reader-package export, comparison and feedback import/refresh. Export produced a reader-package manifest, revision and manuscript files. In the disposable inbox, resetting the record to pending for setup exposed Mark addressed and Dismiss. Selecting Mark addressed worked and removed both actions. The feedback view lacked an action to export a reader comment or reopen the addressed entry. Linux build SHA-256 `e0ddbf139028117073bc7e370ec4385749af26930cf753108d8042283a9b01c0`. [Legacy Coast feedback inbox](workspace-examples/parity-audit/legacy-coast-feedback.png)
- **P2b, P2d and P2e, source and saved data.** Draft preview renders the selected Markdown. Margin review and tool approval do not provide per-change decisions on the last assistant reply. Legacy Coast contains a branching structure and existing relationships. Both books have empty global arc/plan lists, so create those records on copies for the migration check. Both persist a daily target of 500 words. The current controls expose the target and word count, but the checked-in typewriter control and daily baseline display have no identified equivalent. These findings still need desktop retests after restoration.

### Existing-draft follow-up

The baseline above records behavior before the fixes. [P2a–e](../PLAN.md#desktop-port-status)
records the subsequent isolated desktop results. On Linux build `8cc87662`,
the additional Legacy Coast checks used complete disposable copies. Research
showed the reopened ferry question and the crossing arc with both beats.
A saved Return → Opening route produced an exact two-scene Markdown export.
After reopening the route and going Back, choosing Loop and exporting to a
different file gave Return → Return. Both files matched their expected
bytes and the original book remained unchanged.

[The standalone reader check](../sdk/check-standalone-reader.py) opened only
Legacy Coast reader-v2 and exported a comment anchored to “again” in scene-002.
A second desktop opened a separate author project and imported it at line 1.
Both runs used isolated Linux displays and Novelist grants. No reader
manuscript was created.

## P3. Restore session, editor and assistant workflows

| Work | Completion check |
|---|---|
| Session lifecycle, thread organization and startup cancellation | Resume a missing-folder session with Continue and Cancel. Migrate archived and pinned threads, rename/move an inactive thread with a draft, reject moving a running thread, and verify after restart. Abort the first of two startup prompts and confirm the second stays unsent. Restore chooser-based import, rename and export and the sectioned context inspector. |
| Change review and attachments | Restore separate **Thread changes** and **Working tree** views, open file/line and attach a chosen diff. Edit A through the assistant and B externally. Attribute only A to the thread; show both in Git. Attach unsaved buffer, selection and clipboard image, remove one attachment and inspect the remaining request. |
| Command and editor navigation | Restore searchable slash/template/extension palette entries, argument/path completions, keyboard selection, external prompt editor and former keyboard workflows. Exercise definitions/references in Rust and an indexed non-Rust project and return across nested jumps to the original carets. Exercise native local browsing, inactive-tab updates and dirty conflicts. |
| Remaining log, usage and project review | Verify returned-image display, Copy/Save/Attach, thinking visibility, live Bash/retry notices and command results. Preserve completed history/fork work and exercise a long saved branch with media. Recheck goal/thinking, credit refresh and project/account changes with Companion closed. Exercise cross-thread pending decisions, bulk tools, source attribution and Undo. Keep the tested spend and model picker behavior as regression checks. |

## P4. Restore Memory, extensions, settings and service workflows

| Work | Completion check |
|---|---|
| Memory evidence and operations | Seed two candidates with source evidence and one previous decision. Inspect, edit and preview a proposal before approval. Exercise filter, batch, history and shortcuts. From a memory traverse graph → source → session, inspect the context pack and capture/operations/logs, and verify typed settings after restart. |
| Existing extension packages and global settings | Load an existing package that uses status/widget, editor, shortcut, completion and input callbacks. Exercise its actions in the desktop alongside the basic dialogs. Restore and persist UI/code fonts, app zoom, image resizing, history limit, compaction/retry and steering/follow-up controls. Check branch, startup diagnostics and idle review indicators from their ordinary views. |
| Subagents, local models and services | Discover a scoped role, choose its project model, run once, run a chain/parallel job and cancel an active one. Exercise typed playground, grammar, KV and GPU controls and Use in chat. Check Index, MCP resources/reconnect and Ollama operations against available services. Qualify account discovery online and in a fresh/cached offline home, plus OAuth and SSH cancel/reconnect. Record platform/service prerequisites for remaining checks. |

## P5. Qualify a release candidate

1. Run the Windows source archive against the intended release revision. Inspect it for required replacement modules, workbench manifests and assets, then build the extracted source. Record any distinction between packaging a dirty tree and packaging the release revision.
2. Use the project's formatting, Clippy and workspace test checks. Smoke-test desktop launch, CLI, RPC export and local server operations. On each supported release platform verify the packaged startup, migrated data/layout, clipboard, shortcuts and the primary Novelist workflows. Record the binary/revision for each result.
3. Keep an explicit list of cases requiring credentials, a real remote host, hardware or another OS. Record the scope that passed for the early release and the remaining compatibility work separately. Update the [audit](desktop-parity-audit.md) and [worker checklist](../PLAN.md#desktop-port-status) with evidence as items close.
