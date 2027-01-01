# QT workspace design assessment

Design input — *Folio Space — Design and Development Handover*, revision 1.0, 28 December 2026. This is a proposal for QT, based on the repository at `5d69156`. The handover's product name and sample projects are placeholders.

## Recommendation

Build QT’s native Rust workbench with Bevy for windows and input, egui for controls and egui_dock for panel placement. The implementation inventory below describes the original GPUI baseline. Give it one new ability first. **While editing a scene, a user can inspect work in a second project, decide whether to act, and continue typing at the same cursor.** The same interaction should work while coding and monitoring a manuscript review.

The handover's most useful idea is that inspecting work, navigating to it, editing it and authorizing it are separate actions. This distinction informs the panel layout, the runtime contracts and the order of implementation. Start with discrete destinations and real background events. A spatial map becomes valuable once QT can show trustworthy relationships and useful actions on it.

## How the desktop would work

An illustrative Split view, with a background preview open, would look like this.

```text
 QT   Home   ‹  ›   Harbor Lights / Part 1 / Departure     Write ▾   Inbox 1
 ──────────────────────────────────────────────────────────────────────────
 Explorer            Departure.md    Arrival.md         Assistant
 ▾ Part 1            ────────────────────────────        Harbor Lights
   ● Departure       The last ferry                     Suggest · Local
     Arrival                                            Selected passage
 ▾ Part 2            By the time Mara reached …
     Station
                     ┌───────────────────────────────────────────────────┐
 ▾ Project files     │ Engine / Regression tests              Failed   Pin│
     Departure.md    │ 1 failed · Last event: transition test assertion  │
     Arrival.md      │ Inspect output       Open activity        Dismiss │
                     └───────────────────────────────────────────────────┘
 ──────────────────────────────────────────────────────────────────────────
 Activity   Engine · Tests failed     Harbor Lights · Checking scene 4 of 9
```

Example data only. Show a count such as “4 of 9” only when a producer reports both units. The preview belongs to the shell. Its project title stays visible, and closing it returns keyboard focus to the original editor. Opening it leaves the assistant attached to Harbor Lights.

- **Header.** Use the QT name, Home, Back, Forward, clickable breadcrumbs, a layout picker and an attention count. Keep the command palette, Quick Open and sidebar shortcuts. Offer keyboard commands for navigation, pinning and panel moves. Escape closes a preview before affecting navigation.
- **Left.** Use Explorer for the current project. Make the existing Projects and Threads sidebar available on demand as the project navigator. Avoid two permanent trees in narrow windows. Keep the manuscript chapter controls and original project files together.
- **Center.** Preserve tabs, unsaved markers and current editor state. A symbol, scene, graph node or diff can open directly. A project overview is available from the breadcrumb without closing the editor.
- **Right.** Use one tab group for Assistant, Inspector and Review where space is limited. Show the effective project, selected material, provider and granted tools before sending. Distinguish where inference runs from where files are accessed.
- **Bottom.** Keep a compact, cross-project Activity Dock outside each project's rearrangeable panels. Expand one preview at a time. Pin entries across navigation. Never reorder a row under the pointer or keyboard focus. Keep Inbox available even when the dock is hidden.
- **Appearance.** Extend [QT's palette](../crates/qt-app/src/theme.rs) with canvas, panel, code, manuscript, attention and review roles. Start with the handover's sage accent, warm manuscript surface and restrained borders. Keep theme overrides, existing Lucide icons, configurable prose type and monospace code. Pair amber decisions, blue reviews and red failures with labels and icons. Test light and dark themes, reduced motion and narrow panes.

## Navigation and layouts

Use the five scales as direct destinations. Opening a file through Quick Open should remain a single action. Launch into the user's last working context, with Home always available.

| Destination | First useful QT implementation | Later extension |
|---|---|---|
| Portfolio | Responsive project list or grid with active work, unresolved decisions and recent artifacts. Select for a preview, Enter to open. | User-arranged regions, grouping, bookmarks and pan/zoom. |
| Project | Outline of files, chapters, symbols, threads and related runs. Use recorded scene links, index references and tool targets as evidence for relationships. | A graph with filters and a list equivalent. |
| Activity | One identified run with objective, current phase, last meaningful events, affected files, decisions and output. Link back to its conversation. | Checkpoints and resume on supported workers. |
| Artifact | Existing editor, manuscript, story graph, reader or diff. Keep the same open buffer when arriving by another route. | Two projects side by side with separately labelled editor ownership. |
| Focus | Inspect a range in the existing buffer, a symbol, entity or finding. Show the source location and return action. | Compare proposals and re-anchor changed selections with explicit user review. |

Develop uses [offline syntax colours](workspace-engine-e0.md#e547-offline-source-highlighting) for Rust, C/C++, JavaScript/JSX and TypeScript/TSX. Open the same draft in Write for the prose layout. Large files and unsupported formats remain editable in plain text.

In a trusted local Rust project, place the caret on a symbol. Use **Definition** (F12) or **References** (Shift+F12) to start the local `rust-analyzer` with open Rust drafts. Choose a location to jump. **Back** restores the last unchanged source selection. Moving the caret or editing a Rust buffer invalidates the results.

In the focused editor, **Ctrl/Cmd+F** searches the current draft. Use Enter or Shift+Enter to step through matches, then Escape to edit the selection. The [search results](workspace-engine-e0.md#e545-find-in-a-long-draft) follow the open document. Portfolio retains its own project search.

At project detail zoom, **Dependencies** follows the published call index.
**Knowledge** follows saved notebook relationships, including changes made
outside QT. Both use the same sources as the docked graph. External updates
preserve the camera and project selection. Use **Refresh** to retry a failed
read or reload a notebook on a filesystem without native notifications.
Refreshing a graph reads the latest published index and does not start a scan.
Switch to **List** or zoom out to release the map’s subscriptions.

**Adjust local work without leaving the map.** In Portfolio → Resources, select **Adjust subagent slots** on an open local project. The inspector shows running and waiting launches across its threads. Choose a cap or **Hold new launches**. Running children finish normally. A parent waiting on a held task can be cancelled or left waiting until you resume. The status bar reopens the controls while editing. **Existing limits** removes the extra cap. Each project starts with its existing limits again when its runtime reopens.

**Keep three controls independent.** A destination determines what is open. A layout determines which panels surround it. Runtime permissions determine what the assistant can do. The [assistant profile](../crates/qt-app/src/files.rs) is chosen separately in the Assistant pane. Develop, Write and Combined preserve the current profile. Switching to Develop from a read-only review must never silently grant write access. Keep the new local-project workflow intact. Changing layout alone must never create manuscript metadata.

| Layout | Initial panel arrangement |
|---|---|
| Develop | Explorer and symbols, source tabs, Assistant, collapsible diagnostics and tool output |
| Write | Chapters and files, prose tabs, scene details and story bible, Assistant |
| Plan | Existing corkboard or story graph with outline and properties |
| Research | Reference document, sources and linked notes, scoped Assistant |
| Review | Changes or findings list, comparison, decision controls and evidence |
| Focus | Current surface with side panels collapsed and a compact attention indicator |

Focus layout can show a full file. Focus destination isolates a particular target. Retain Thread as a direct conversation command and Split as a quick way to show Assistant alongside the current editor. A true two-project split needs a separate command and an explicit assistant target.

### Moving a panel

Drag a tab onto another tab group or an edge to dock it. For a floating panel within QT, right-click its tab and choose **Eject**. Drag the floating tab back to the group where it belongs. QT saves the last painted position and size in the project layout. A floating panel can be restored on restart.

For a second desktop window, right-click **Navigator**, **Threads** or **Companion** and choose **Open in separate window**. From the main window you can also use **Ctrl K** and search for **Open Threads in separate window**, for example. One panel can occupy a separate window at a time. Its tab stays in place. Use **Dock back**, close the second window, or choose **Dock Threads back** in the main palette. The native window is temporary. Changing project or layout, leaving the workspace, or restarting returns the panel to its dock.

When the platform provides both client positions, the panel header also offers **Drag to dock**. Move the detached window clear of your destination. Drag the handle onto a visible tab to [join its group](workspace-examples/panel-drag-group.png), or release over the [original panel slot](workspace-examples/panel-drag-target.png) to return there. Escape or a drop over another panel’s content keeps the window separate. To split a group, drag the returned tab to the desired edge.

The native panel uses its own Bevy window, camera and egui context. Both windows render the same project state. The editor, conversation, review decisions and runtime stay with their existing owners. The detached panel uses the current layout and theme. A confirmation to close the main window still checks unsaved work.

Linux verification used isolated Xvfb profiles. The [floating Companion](workspace-examples/panel-floating-restored.png) returned to the same measured position and dimensions after restart. Redocking survived a second restart. The [native Navigator](workspace-examples/panel-native-navigator.png) opened a file in the original editor. Closing the native Threads window preserved that editor’s unsaved changes. The [Companion draft](workspace-examples/panel-native-companion.png) survived docking and the next preset change closed the detached window. See `sdk/check-floating-dock.py`, `sdk/check-native-panel.py` and `sdk/check-native-companion.py`. Other panel types can still float inside QT. The separate `--drag-back` check displaced Navigator to (1600, 120) on a private 3200 × 2000 X11 screen. Escape and a drop over the editor kept Navigator separate. Dropping on the visible original slot restored it without changing the unsaved Rust buffer or disk bytes. On Linux e1fdfbdf, `--drag-group` moved Navigator to Companion’s tab group and focused its file list. The native window closed and no duplicate Navigator remained. The original-slot test passed again. Saving and restarting retained the right-side tab order on e1fdfbdf and b43d12d7. When zoom or group size changes, the main tab strip scrolls just enough to [show the active tab](workspace-examples/active-tab-zoom.png). You can scroll it independently afterward. Physical monitor transitions and other window systems remain unqualified.

## What QT can reuse and what must change

| Existing implementation | Design consequence |
|---|---|
| [Shell](../crates/qt-app/src/shell.rs) retains workspaces by path and already aggregates Active rows from open projects. | Add shell-level navigation history, selected item, preview, pins and inbox. A preview must bypass project activation. Show unopened projects as having unknown live status unless a runtime reports otherwise. |
| [Workspace](../crates/qt-app/src/workspace.rs) pumps background events and clears per-thread activity when a receiver closes. [Run status](../crates/qt-app/src/run_status.rs) describes live phases. | Reuse live labels for a read-only preview. Record terminal outcomes before cleanup. A conversation may contain many runs, and a worker may outlive its parent turn. Give runs independent identities. |
| [Agent events](../crates/qt-core/src/agent.rs) include tool, retry and compaction events. AgentEnd carries usage and an abort flag. [Worker summaries](../crates/qt-subagents/src/coordinator.rs) expose worker state. | Derive one shared activity summary from real events. Record failures and review requests explicitly. An unaborted end alone proves neither success nor acceptance. Keep progress separate from lifecycle. |
| [Approval queue](../crates/qt-core/src/tools/mutation.rs) assigns engine-local IDs. [Engine](../crates/qt-core/src/engine.rs) executes an approved mutation separately and does not append its result to a conversation. | A bare mutation ID is unsafe across projects. Until ownership and result routing are explicit, offer **Open owning project** for approvals. Distinguish **Approve command**, **Approve plan** and **Accept change**. |
| [Editor](../crates/qt-app/src/workspace/editor.rs) tracks revisions, [file saves](../crates/qt-core/src/editor_files.rs) compare expected disk contents, and [prose review](../crates/qt-app/src/workspace/editor/novel/editorial.rs) checks expected text. | Reuse these safeguards for Focus. Bind each proposal to project, artifact, base revision and range. If the source changes, offer compare or regenerate. Separate already-executed tool diffs from unapplied proposals. |
| [ProjectDock](../crates/qt-app/src/workspace/dock.rs) has independent Editor and Split arrangements. Panels are currently non-closable. | Use stable panel keys, register panel reconstruction and exercise GPUI's existing DockArea dump/load support. Store versioned layouts per project and preset. Add Hide, Reopen, Move and Reset current layout. Hidden panels retain buffers. |
| [Editor navigation](../crates/qt-app/src/workspace/editor/navigation.rs) has local jump history. [Project records](../crates/qt-core/src/projects.rs) use local paths, including local state roots for SSH. | Add shell Back/Forward entries with project identity, destination, focused panel, active tab, selection, scroll and optional graph viewport. Restore only after loading succeeds. Preserve remote editor restrictions. |

## Runtime and persistence decisions

- Keep the UI in **qt-app**. Store navigation and layout preferences in user-local application state. Keep private previews, provider references and camera positions out of shared manuscripts and repositories.
- Use **qt-core** for activity identity, decisions, revision checks and validated commands exposed through Engine, Conversation and AgentEvent. Let **qt-runtime** coordinate worker and provider events. Reuse **qt-novel** scene IDs and **qt-index** locations. A common link format can point to both without merging their storage models.
- Assign a durable project identity with a mapping to its current root, plus distinct session, run, worker and decision IDs. Persist meaningful state transitions, evidence references and unresolved reviews separately from Pi-compatible chat history. Never persist credentials or full tool arguments in global previews.
- Route commands by explicit owner and expected state. Recheck the current policy, target, decision version and relevant file revisions. A duplicate approval must not execute twice. Deferring changes inbox visibility only. Show Pause or Resume only when the runtime can honor it. After restart, reconnect to verifiable live work or mark it interrupted. Never automatically replay a command.
- The dock, inbox, overview and activity view should read the same summaries. Coalesce streaming UI updates and keep filesystem, indexing and network work off the GPUI thread. Avoid starting all project runtimes when displaying Portfolio.

## Recommended delivery order

1. **Prove the cross-project workflow** (ACT-01–04, NAV-04, EDIT-03). Build the compact dock from the existing Active list, add read-only preview, pinning, explicit Jump and Back. Retain real failures after completion. Use two real workspaces and a deterministic local task. Verify the editor, selection, scroll, unsaved text, composer draft and provider scope survive the round trip.
2. **Make decisions trustworthy** (ACT-05–07, REV-01–03, AI-01–03). Introduce durable run ownership, inbox, scoped decisions, evidence and recovery. Test identical local mutation IDs in two projects, duplicate clicks, changed permissions, stale edits, disconnects and restart. Only then enable cross-project actions in previews.
3. **Unify navigation and layouts** (NAV-01–03, NAV-06, EDIT-01–02, LAY-01–03, VIS-01). Add the five discrete destinations, keyboard equivalents, revision-aware Focus and persistent panel presets. Verify layout reset affects one project and preset, and the previous editor survives a missing file or unavailable SSH target.
4. **Expand the spatial experience** (NAV-05, EDIT-04, VIS-02). Add persisted region positions, bookmarks and two-project editing. Introduce continuous zoom only on overview canvases after testing discrete navigation. Measure input latency, event bursts and memory with many open workspaces from the first milestone.

**Release demonstration.** Edit an unsaved chapter in one project. Run tests in a second project. Inspect the failure from the dock without leaving the chapter. Jump to the failing file, inspect a proposed correction, and return to the original selection. Repeat with an approval, an intervening file edit and a restart. The second run must surface the conflict and must never execute the same approval twice.

## Portfolio under streaming load

Linux debug build `b6946503` ran `python3 sdk/measure-zoom-load.py target/p5-rc/owner214-qt target/p5-rc/owner214-zoom2`. The test used a private 1600 × 1000 Xvfb screen at 60 Hz, a 1320 × 880 QT window and Mesa lavapipe through the explicitly selected Vulkan ICD. Two streams from a local fixture in separate projects delivered 628 and 629 chunks during 31.6 seconds. The test matched both completed replies against the emitted chunks and project session headers.

| Visible response | Samples | Median | p95 |
| --- | ---: | ---: | ---: |
| Phase 1 composer | 18 | 37 ms | 39 ms |
| Composer before Portfolio | 18 | 21.15 ms | 27.79 ms |
| Portfolio wheel to changed grid | 18 | 14.15 ms | 23.95 ms |
| Composer after Back | 18 | 19.54 ms | 29.04 ms |

The grid strip remained stationary before each wheel event. Each event changed the persisted camera in the intended direction. Three round trips between 175% and 67% returned to the initial scale within 0.001. X11 polling detects a visible change and includes the cost of sampling. It cannot establish exact GPU completion, frame cadence or physical display latency. With 18 samples, nearest-rank p95 is the maximum.

The two typing samples met the 50 ms comparison target. Memory was higher. Phase 1 recorded 289 MiB idle and a 307 MiB sampled peak. This run used 416 MiB idle, 620 MiB while on the map and 620 MiB peak by process high-water mark. The historical window size, driver and exact sampling points were not recorded. The current high-water mark includes startup, two editors and active streams. The comparison does not isolate zoom's contribution or establish a speedup. [Raw measurements and camera states](workspace-examples/portfolio-loaded-zoom.json)
