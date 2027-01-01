# Implementation register

[Current checkpoint and open release requirements](implementation-checkpoint.md)

[PLAN.md](../PLAN.md) defines scope. [The register](implementation-register.jsonl) stores a record per checkbox, including nested and previously checked requirements. Each record preserves the initial requirement, the current location, and any explicit evidence. The entire PLAN block, including subordinate tests, remains binding. Pending means the fresh audit is outstanding even when historical checks exist. A completed subtask never certifies its parent.

Run `python3 sdk/sync-register.py` after updating the plan. Run `python3 sdk/sync-register.py --check` to validate the recorded states and prerequisite graph without rewriting the register. Edit the JSON lines to record assignments and results. A changed requirement needs reconciliation to preserve its original ID. The coordinator owns integration and validation. States are Pending, Blocked, In progress, Awaiting review, Awaiting integration, Awaiting validation and Complete.

Each dependency ID is a prerequisite of its row. The separate parent field records indentation in PLAN. The synchronizer rejects unknown prerequisites and dependency cycles before writing. A blocked row identifies an unavailable external input or an unmet prerequisite in its issues field.

## Dependency order

1. Preserve Pi, storage, engine and desktop contracts. Audit foundation and runtime in parallel with existing desktop regressions. Current code takes precedence over historical GUI evidence when identifying gaps.
2. P1a input and P1b transcript precede P2 manuscript recovery. P2a versions, P2b suggestions, P2c feedback, P2d planning and P2e drafting require package authority, document revisions and independent saved-data fixtures. P3 session and startup work can proceed independently. P4 services follow safe project switching. P5 packages the integrated revision.
3. E0 ownership → E1 project isolation → E2 packages → E3/E4 native and Wasm boundaries → E5 lifecycle and containment → E6 workbenches. Spatial layers use host project identity and independent presentation. No camera or layout choice grants tools.
4. Novelist package → manuscript and route data → style and memory → reviewed edits. Keep native Twine play separate from static inference. Preview performance comparisons require identical inputs and the existing device. Publisher and Instagram have separate approval contracts. Local release simulations precede any approved account test.
5. Repeat checks on the integrated tree, including formatting, strict Clippy, workspace tests, isolated desktop, platform builds, compatibility and release checks. Audit all entries before issuing the final report.

## Current handoff

- The current source includes a large in-progress Bevy migration. Keep existing changes. Use disposable copies of project-first and legacy-coast, a private agent home and isolated X11. Never script the live desktop.
- Desktop P1 and P2a–e have fixture evidence in PLAN. P3 has evidence for thread moves, change review, native Linux browsing, completions, context attachments and nested source jumps. The bx desktop exercised nested keyboard Back, formatting, live status and cancellation. P4 has isolated evidence for settings across projects, Memory, extension dialogs and hooks, subagent scope, SSH, model discovery and local service operations. P5 uses the frozen input tree recorded in PLAN. The frozen Windows input tree is 8b218717. The later Novelist and command presentation work is separate. Linux cb rechecked layout, manuscript editing and export, two-project credential changes, paginated MCP resources and deferred startup commands. See the [preliminary spatial review](audit-spatial.md). See [restoration acceptance](desktop-parity-restoration.md).
- External checks need separately approved accounts, assets and destinations. Keep local work moving independently. An earlier Windows build cannot verify subsequent source changes.

## Audit index

The reports link current implementation to verification, with historical observations labelled separately.

- [Baseline and editor](audit-e0.md), [project host](audit-e1.md), [package and provider boundaries](audit-plugins.md), [release gates](audit-e56.md)
- [Novelist](audit-novelist.md), [earlier manuscript requirements](audit-novel-history.md), [publishing](audit-publishing.md)
- [Tools](audit-tools.md), [index and workers](audit-index-workers.md), [CLI and extensions](audit-cli-extensions.md), [GUI](audit-gui.md), [services](audit-services.md)
- [Desktop host](audit-desktop-host.md), [shell](audit-shell.md), [historical manuscript acceptance](audit-novel-history.md)

Every register row now has an initial review or recorded evidence. The register keeps source review, validation, platform checks and completion separate. The Windows build uses a frozen input tree. The 8b218717 release was built on dell and read back twice from the requested SMB share. The previous db523be6 package is preserved in its dated directory. See the [release receipt](../PLAN.md#windows-release-from-dell).
