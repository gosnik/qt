# Layout and navigation history review

Source and recorded Linux evidence review. The current desktop uses Bevy for
the viewport and egui/egui_dock for fixed workspace chrome and docking.
Historical GPUI implementation details are not current acceptance evidence.
The following rows retain limits of the recorded checks.

| ID | Evidence and remaining scope |
| --- | --- |
| 05190f561a9a | `qt-novel/src/twine.rs`, `package/twee.rs`, and `tests/twine_native.rs` preserve inert source, identity and map information and reject ambiguous edits. [G11](audit-novelist.md) and the Harlowe/SugarCube desktop gates in PLAN cover stock traces and edited round trips. Native constructs outside the structured subset remain source-editable; do not infer complete static resolution. |
| 4112ca6557c3 | `layouts.rs` binds the manuscript inspector to Write; `qt-novel/src/book/` owns project metadata and history. P2 existing-draft checks and `sdk/check-bible-history.py` (owner76/79) exercised versions, alternates and restore. Preserve clean-document and project reservation guards; concurrent external writers are not covered by a UI-only smoke test. |
| 788c78257019 | `navigation.rs` tests multi-hop Back/Forward, forward invalidation and missing destinations. `desktop/trail.rs` and owner30-return cover direct navigation and return with unsaved selection; project overview is on demand. No fresh all-destination missing-file desktop run was identified. |
| 44772450a054 | `layouts.rs` owns named presets and per-project snapshots. `sdk/check-redock-project.py` owner53-redock6 and owner56-redock-compose4 cover drag, resize, restart, isolation and reset; owner54 writing-presets covers six presets at 1×/2×. GPUI native dock integration is historical. Current dock is egui_dock. |
| c20c33cbcf53 | `desktop/project.rs` and `layouts.rs` construct Split and retain project layout. PLAN records 100-file/minimum-width checks; owner53-redock6 verifies actual divider drag and separate project reset/restart. Full upper Files/Editor and lower Agent geometry at every minimum width is not established by the redocking fixture alone. |
| 4bc773b697c2 | Dock state and pane visibility are managed in `layouts.rs`. Owner53-redock6 demonstrates moving Companion into the editor group and resizing, with source retained and project isolation. Owner33–36 compact checks cover narrow layout. Exhaustive edge drops and all hide/restore combinations remain unverified. |
| af743afd6462 | Develop and Compose (serialized Write) use resizable dock trees in `layouts.rs`. Owner56-redock-compose4 verifies editor/Companion grouping, split change, restart and reset; owner54 verifies named writing presets at both scales. Bevy/egui chrome is current. |
| c658c064f317 | `files.rs`, `files/navigator.rs`, and `files/writer.rs` support plain Markdown, draft creation, counts and editing without a book. PLAN P2 and owner54/56 cover ordinary files and Compose persistence; owner92 covers formatted editing and navigation. Book tools require explicit activation; full managed-book and Twine qualification is tracked separately. |

These are bounded observations. Refer to [Novelist foundations](audit-novelist-foundations.md),
[shell audit](audit-shell.md), and [service audit](audit-services.md) for
additional acceptance limits and historical evidence.
