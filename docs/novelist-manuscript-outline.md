# Live manuscript outline in Novelist

Add an **Outline** dock for the Markdown draft open in QT's ordinary editor. It follows unsaved edits and jumps to the corresponding heading in that same editable buffer. The first slice works in an existing Markdown folder as well as a linked scene. The outline reflects document structure. Novelist's book order and approved story data continue to come from their existing sources.

## N10a · Live Markdown outline and source jumps

- Register the Outline as a host-rendered Novelist surface with a stable package view ID. Show a nested list of the active Markdown document's headings and their line numbers. Support keyboard navigation and Enter to reveal a heading and return focus to the editor. Activate the same dock when requested again. Respect the current project and live package grant, including at jump time. [Novelist registration](../examples/workbenches/novelist/init.rhai) · [Workbench SDK](workbench-sdk.md)
- Start with the workspace's existing Markdown parser as the baseline. Extract actual heading nodes with source positions, including repeated titles at distinct ranges. Respect Markdown block structure when identifying headings in fenced examples and other non-outline content. Keep existing manuscript publishing on its current parser and export paths. [Workspace dependencies](../Cargo.toml) · [Markdown parser](https://docs.rs/markdown/latest/markdown/fn.to_mdast.html)
- Parse an immutable snapshot on a bounded worker. Coalesce typing and tag the result with project, artifact, document session and revision. Publish it only for the current document and revision. Show a refresh state while newer work is pending. Treat old rows as unavailable for navigation. Release cached state on close, project switch or package disable. Reuse the current editor's revision model and the accepted background Find pattern. [Document revisions](../crates/qt-core/src/documents.rs) · [Find in a live draft](../crates/qt-app/src/files/find.rs)
- Use the parsed source span and the current buffer to convert UTF-8 byte offsets to the editor's character positions. Recheck identity and revision when the author activates the row. Reveal and select the heading in the open buffer, preserving its unsaved text and undo history. If the document changed, refresh the outline before jumping. Reuse guarded editor navigation and keep the outline contract independent of the editor's layout path. [Editor navigation](../crates/qt-app/src/files.rs) · [Guarded source jumps](../crates/qt-app/src/files/rust_nav.rs)

## N10a.1 · Verify both features on an existing draft while editing

Use a scratch copy of the previously used original [Breakwater draft](../crates/qt-novel/tests/fixtures/outline-breakwater.md). Keep the fixture untouched. Open the copy in an ordinary local Markdown project with Novelist enabled. Drive the desktop on an isolated display and record the fixture hash, visible rows and the exact target of each jump.

1. Confirm the initial hierarchy is **The last crossing → The signal**. Select each row from Outline and verify the correct heading is visible and selected in the active editor. Include one keyboard jump.
2. With the draft unsaved, insert accented text and an emoji before the scene heading. Rename **The signal** to **The beacon**, add a second **The beacon** below it and insert a fenced example containing a heading marker. Check that the live outline updates, shows two separate beacon rows and skips the fenced example. Jump to both rows and verify their distinct selections after the Unicode edit.
3. Undo a heading change and switch to another Markdown tab while a refresh is pending. Verify that outdated rows cannot jump into the other document and returning to the draft restores its current outline. Confirm the draft stays dirty and its undo stack still works after the jumps. Restart or reopen once to verify the dock recovers with the expected active source.
4. Compare the original and working-copy disk hashes before any explicit save. Confirm that the run uses the existing draft without creating `novel.json`. Add focused regression checks for duplicate headings, Unicode offsets, a same-length heading edit, stale worker results and keyboard focus. Record what was observed in `PLAN.md` before closing the gate.

Use the long-draft editor workload as a separate timing check. Compare outline refresh and typing responsiveness with the dock closed and open on the same build, and check for dropped input. That benchmark supplements the interactive Breakwater run. [Existing long-draft and editor checks](workspace-engine-e0.md#e545-find-in-a-long-draft)

**Parser baseline.** A temporary probe linked to the workspace's existing `markdown` build found the two original headings at byte spans `0..19` and `274..287`. After an in-memory Unicode insertion, heading rename, duplicate title and fenced example, it returned three distinct heading spans and skipped the fenced marker. The isolated live outline and jump gate passed on the scratch copy described below.

## N10b · Qualify an incremental Tree-sitter backend

Keep the outline and source-jump contract independent of the parser. Compare the baseline with a compatible Markdown Tree-sitter grammar on the same drafts and edit sequences. Wire exact byte edits to the parser and reuse the prior tree when the edit chain matches. Rebuild from the current snapshot after missed edits, whole-buffer replacement or reload. Combine literal edit spans with changed syntax ranges for downstream invalidation. Confirm equivalence for heading positions, Unicode and incomplete markup. Adopt the incremental backend when measurements justify it. Keep any grammar dependency pinned and documented through the workspace dependency rules. [Tree-sitter incremental parsing](https://tree-sitter.github.io/tree-sitter/using-parsers/3-advanced-parsing.html) · [Markdown grammar scope](https://github.com/tree-sitter-grammars/tree-sitter-markdown)

## N10c · Narrative symbols and source navigation

Resolve explicit references and confirmed aliases to existing story-bible IDs. Add **Go to profile**, **Find references** and scene-relative hover. Keep ambiguous names as candidates for the author. Use stable project-qualified source anchors and existing viewpoint and route scope. Let each view expand the same typed reference rather than maintain its own character index.

## N10d · Continuity diagnostics and semantic proposals

Reuse Story Memory, approved canon and route projections for diagnostics. Display author-defined violations, probable inconsistencies and editorial suggestions as separate categories. Make deterministic checks local. Put optional dialogue attribution and event extraction on a revision-pinned worker, with author-reviewed proposals and cited evidence. Reuse the outline source-jump contract for every diagnostic.

## N10e · Reviewed manuscript edits and shared host queries

Preview rename and restructuring over validated source references. Apply approved edits through existing transaction and undo guards, with a fresh revision check for every target. Share document, anchor and preview primitives with the code editor. Expose bounded typed host queries to Novelist and later plugin consumers. Keep the narrative rules in `qt-novel` and the parser implementation behind that boundary.

## Breakwater verification

Novelist 1.7.0 was packed from the example workbench and installed in an isolated agent home. The test activated only the three existing grants for story graphs, layout and manuscript UI. The [original fixture](../crates/qt-novel/tests/fixtures/outline-breakwater.md) and the 606-byte project copy both had SHA-256 `5f370f6e29415cb1cadb10683d69dbb4ca87e3e2591893545c1d789f29a4428a` before and after the run. The plain project contained no `novel.json`. The desktop ran on a private Linux Xvfb display.

| Check | Observed result |
|---|---|
| Existing draft | Clicking the parent selected `# The last crossing` on line 1. [Down and Enter](workspace-examples/outline-keyboard.png) selected `## The signal` on line 9 and returned focus to the editor. Clipboard reads verified the selected text. |
| Unsaved edits | Inserted `Été 🌊` and a blank line at the beginning. Replaced The signal with The beacon without changing its length. Appended a fenced example containing `## False heading` and another `## The beacon`. |
| Duplicate labels | The only rows were The last crossing on line 3 and The beacon on [line 11](workspace-examples/outline-first.png) and [line 26](workspace-examples/outline-duplicate.png). Both selections copied the same heading text. Their highlighted locations were distinct and the second preceded “Second arrival.” |
| Undo and switch | Adding a character before the last heading removed its row. Undo restored the row. After another input an immediate switch to second.md showed only Another draft and Elsewhere. Returning restored the unsaved headings. A regression test forces a late worker reply after a same-length edit and after a tab change. |
| Restart | Terminating the isolated process and [reopening](workspace-examples/outline-recovery.png) recovered the dirty Breakwater buffer, active Outline and both duplicate rows. |
| Grant | Disabling the package from a second CLI with the window open removed the rows on the next live check. A jump could not proceed. Re-enabling and refreshing restored the outline. Checks run on opening, parsing and jumps, and on later draws after two seconds. An idle window does not poll continuously. |
| Linked scene | A separate scratch project used **Add as scene**. [Keyboard navigation](workspace-examples/outline-linked.png) selected the original scene heading. Its unsaved rename updated the row. The Markdown file kept its original hash. |

The parser currently lists document-level ATX and setext headings. It excludes front matter, code fences, quoted samples and list contents. A 110 ms delay coalesces changes. Two worker slots bound concurrent parsing and checks. The parser consumes immutable snapshots. Host identity includes the root, path, optional artifact, document session and revision. Editing invalidates old ranges even if the new text has the same length.

### Long-draft control

The same development binary opened a 1,111,658-byte Markdown draft in Write. With the dock closed and then open, the test inserted and removed a character in the first heading seven times. It compared first-line pixels with the initial state and discarded one warmup pair. A further burst of five letters and five deletions was saved in both directions. All 48 edit events were recorded and both runs saved the exact edited and restored bytes.

| Outline | Visible edit median | Maximum | Restored heading visible after deletion |
|---|---:|---:|---|
| Closed | 85.18 ms | 106.52 ms | — |
| Open | 126.79 ms | 176.25 ms | 392, 446, 436, 406, 401, 400 ms |

These observations include event dispatch and presentation on Xvfb. The heading times include the debounce interval. A single ordered pair cannot isolate parser cost from full-document layout and other load. Repeat with an optimized binary and compare the incremental backend in N10b.

### N10b parser comparison

Keep the CommonMark parser as the default. The optional Markdown block grammar improves repeated edits in a collection of short scenes, but slows down edits inside a long, uninterrupted paragraph. Matching the fixtures does not establish equivalence across all Markdown.

Run the optimized comparison with `cargo test --release -p qt-novel --features outline-probe --lib compare_parsers -- --ignored --nocapture --test-threads=1`. Each case alternates a one-byte substitution and its inverse. After two warmups it measures 20 iterations. The incremental time includes copying the previous index on the worker, replaying the edit, checking the resulting bytes, collecting changed ranges and extracting all headings. Every iteration compares titles, depths, line numbers, byte spans and character selections with CommonMark. Times exclude editor layout, snapshots supplied by the host, debounce and presentation.

The desktop experiment requires both `--features outline-probe` on qt-app and `QT_OUTLINE_INCREMENTAL=1`. With `QT_OUTLINE_TIMINGS=1` it logs counts, reuse, fallback and duration without draft text or paths. A visible Outline retains the last accepted tree and up to 64 edits with at most 64 KiB of insertions. Workers apply the chain to private copies. A missing revision, reload, replacement or replay mismatch causes a fresh parse. A parse timeout or uncertain interpretation falls back to CommonMark. Examples include link references, a byte order mark and a final line starting with a heading marker without a newline. The latter guard also covers a marker inside an unfinished fence. Worker results must still pass the same session, revision and live package checks.

Median / p95 in milliseconds on this Linux host. Other builds were active during this run. These are observations, not release thresholds.

| Draft and edit | CommonMark | Tree-sitter fresh | Tree-sitter edit |
|---|---:|---:|---:|
| Breakwater, 606 bytes | 0.045 / 0.047 | 0.087 / 0.088 | 0.070 / 0.073 |
| 1,111,658 bytes, heading | 110.197 / 117.326 | 114.099 / 117.179 | 87.614 / 91.179 |
| Same draft, middle | 187.597 / 202.517 | 150.206 / 168.177 | 213.981 / 223.998 |
| Same draft, near end | 206.308 / 255.054 | 153.035 / 186.485 | 244.516 / 290.370 |
| 640 Breakwater copies, 387,840 bytes | 64.654 / 98.913 | 67.567 / 84.583 | 16.614 / 29.769 |

On an isolated Xvfb display, the experiment selected **The signal** with Enter, followed the unsaved change to **The beacon** and a Unicode prefix, skipped a fenced heading and selected the second duplicate at line 26. The scratch file retained its original bytes. The long draft exposed an overlap problem. While workers owned the only tree, 14 of 16 parses rebuilt from scratch. After sharing the last accepted index, eight inserts and eight backspaces spaced 180 ms apart produced 13 worker reports, all with reuse. The heading disappeared and returned as expected. A superseded worker can still finish, but cannot replace current rows.

The final development build also saved and reversed a five-character burst byte-for-byte in the long draft. Appending a heading externally caused a cold rebuild and showed **New arrival** at line 10,903. The first pixel timing attempt after the overlap test timed out waiting for the original editor pixels. A fresh isolated session completed all seven edit pairs. Excluding the warmup, the visible edit median was 173.69 ms and the maximum was 336.96 ms. Restoring the heading took 336–958 ms. Other builds were running, so these figures cannot establish a desktop speedup. The optimized follow-up below supersedes this timing sample.

### Optimized desktop comparison

[Six runs with per-key samples and probe records](workspace-examples/outline-timing.json) used the same 1,111,658-byte draft and binary on isolated Linux Xvfb at 60 Hz. The second pass reversed the order. Each run discarded one warm-up pair, then measured six insertions and six deletions by polling for matching glyphs. Times include dispatch and presentation. The heading column includes debounce and measures the 12 deletions restoring the heading per backend.

| Outline | Visible edit median / max (ms) | Heading restored median / max (ms) |
|---|---:|---:|
| Closed | 44.3 / 54.1 | — |
| CommonMark | 44.1 / 51.1 | 301.2 / 333.3 |
| Incremental | 45.2 / 50.5 | 280.1 / 291.2 |

Both incremental sessions logged 18 tree reuses each, including setup and burst edits. Every run saved five rapidly typed characters and then restored the original bytes without an agent request. The incremental parser refreshed this heading sooner, with no clear typing benefit. Keep CommonMark as the default. These samples cover one document shape and virtual display.

```sh
CARGO_PROFILE_RELEASE_LTO=false CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16 cargo build --locked --release -j4 -p qt-app --features outline-probe
cargo build -p qt-cli
env -u DISPLAY -u WAYLAND_DISPLAY python3 sdk/measure-outline.py "${CARGO_TARGET_DIR:-target}/release/qt" "${CARGO_TARGET_DIR:-target}/debug/qt-cli" target/outline-comparison
```

### N10c verification

Open **Outline → Story** on a Markdown draft. The saved notebook supplies stable IDs. Write an explicit `@id` or use **Story bible → Edit profile → Confirmed aliases** to authorize an exact spelling. A plain display name is a candidate unless explicitly confirmed. A shared label always needs author disambiguation. Choosing a candidate inspects its profile without linking the mention. **Find references** counts only links. Markdown front matter, inline and fenced code, and link destinations are excluded. This first matcher uses case-sensitive, contiguous source text within Markdown text nodes.

The isolated desktop opened a plain Markdown project with no notebook or manifest. The empty Story view left the directory unchanged. With a notebook and an unsaved edit, [four exact links](workspace-examples/outline-references.png) remained after filtering out an ambiguous Mara. Clicking the alias copied exactly “The Pilot”. An external notebook edit blocked the next jump. The original Markdown stayed identical. The guarded profile worker saved, deduplicated and cleared aliases while preserving scene evidence.

**Search other saved scenes** is an explicit author search across the linked manuscript. It reads saved versions of other scenes and refuses to replace a dirty destination. In the four-scene example the saved result opened left.md at the correct alias after accented text and an emoji. Returning to Merge retained the unsaved insertion. This search can reveal other branches. The hover itself uses only approved facts disclosed before this arrival. The author description appears separately on profile inspection.

On the same Merge scene, [Left](workspace-examples/outline-left.png) disclosed “Mara: lit the beacon” and [Right](workspace-examples/outline-right.png) withheld it. No branch facts appear before choosing a saved Reader visit. The route stayed selected during a draft edit. Automated checks cover wrong arrivals, an externally replaced checkpoint, changed prose, a newly introduced graph, notebook changes and a same-length target edit. Both Outline and Story bible must be authorized. Route actions also require Preview.

### Using narrative checks in a draft

- **Outline → Wording** finds an exact, case-sensitive phrase in prose. The phrase lasts while the dock is open. Select a match to edit it in place. This check runs locally and skips code and link destinations.
- **Story Memory → Style and Pacing** can return an editorial suggestion after a reviewed request. **Show in draft** selects its cited words only when the quote resolves uniquely in the reviewed scope. A repeated quote stays visible without a jump. Following the citation sends no further request.
- **Continuity** asks about different approved values with matching source, reveal, subject, audience, property and day. Follow either evidence span to inspect it. The question leaves the ledger unchanged.

### Switching a confirmed name

In **Outline → Story**, choose **Go to profile**. Select two confirmed aliases, then choose **Preview name change**. [Review the line numbers and replacements](workspace-examples/outline-alias.png). **Cancel** leaves the draft alone. **Apply to draft** makes one undoable edit. Normal saving rules apply. The saved notebook, other drafts and profile aliases stay unchanged.

The action needs both Outline and Story bible access. A selected route also requires Preview access. The host checks the saved file, current buffer, notebook and applicable manuscript and route revisions again before applying. A stale review requires a new preview. The action supports up to 200 unambiguous occurrences in the active draft. It skips explicit IDs and protected Markdown references and refuses changes that alter parsed document structure. The profile and inactive drafts stay private to the host.

### Reviewing several drafts together

Open the drafts first. In the profile, expand **Include open drafts** and select
the other documents that should change. The active draft is always included.
[Review each draft and source line](workspace-examples/outline-multiple-drafts.png)
before applying. Every selected draft must contain a safe occurrence. A group
can include 16 Markdown drafts totaling up to 4 MiB. Each draft can have up to
200 unambiguous occurrences.

Apply exchanges all selected buffers in memory together. QT checks the whole
group before changing any buffer. Each file saves separately under the usual
conflict and autosave rules. In **Outline → Story**, use **Undo name change**
or **Redo name change** from an affected draft for the most recent group.
Keep the drafts open. Changing any of them invalidates the group, even when
a later editor undo restores the same bytes. The editor's Ctrl+Z operates on
the current draft. Reloading project packages clears group history.

On isolated Linux, `sdk/check-group-alias.py` and `--page` checked cancellation,
application, undo and redo against both open drafts, followed by separate
explicit saves. Links and inline code retained their original source spelling.
The notebook stayed unchanged. `--local-undo` in each presentation preserved
a prior unsaved edit and left the other draft alone. `--stale` and `--revoke`
checked rejection after changing the second file externally and revoking the
package through another manager.

### Moving a section within the draft

Use **Outline → Headings** to go to a chapter or section. Choose **Move up** or **Move down** below the list. [Review the proposed move](workspace-examples/outline-section.png) by its heading, line range and the neighboring heading it will cross. These actions appear when a sibling exists. A chapter carries its subsections with it. Sections cannot move across parents. This changes the open document only. It does not reorder scene files.

**Cancel** keeps the original order. **Apply to draft** selects the heading in its new position. Undo restores the previous order in one step. Editing the draft invalidates an outstanding preview. The host rechecks the saved file and Outline grant at apply time. The Markdown parser checks that the result contains the same blocks in the expected order and that reference definitions still resolve to the same destinations.

The isolated Linux check used the Breakwater fixture with a second section called The tide containing a Detail subsection. Moving The signal down and back preserved exact bytes through save, undo and redo. The stale run verified that the previous Apply location could not change the edited draft. Run `python3 sdk/check-section-move.py <qt> <output> <qt-cli>` with and without `--stale`.

### Shared document navigation

Software symbols and Novelist headings use the same host-side navigation
types in `qt_core::documents`. A `DocumentVersion` identifies the live editor
session and its exact revision. Each `NavigationRow` has a label of at most
256 Unicode scalar values plus an optional ellipsis and an opaque
`DocumentAnchor`. A `NavigationPage` returns at most 128 rows at a time.
Truncating the label never shortens the selected source range.

The active document must still match when the host resolves a jump. Changing
a tab, reopening a file or undoing an edit back to identical bytes cannot
make an old range valid. The host rejects reversed and out-of-bounds ranges.
Novelist still requires its Outline lease. The core types carry no raw
document, path, file permission or agent authority. The Rust host keeps the
version and selection. A [separate Rhai grant](workbench-sdk.md#filtering-draft-headings)
allows the Outline owner to receive a page of titles and return positions
within that page. It cannot inspect arbitrary documents or return a new span.
Wasm and native providers do not inherit this permission.

The isolated [writer page](workspace-examples/outline-filtered-page.png) and
Source both selected the last edited title from the second page of 160 headings.
Copy returned the visible title in Page and the exact Markdown heading in Source.
Editing and undoing cleared the filter. The revoked case refused a click before
reloading the panel. The saved file stayed unchanged throughout. Run
`sdk/check-navigation-page.py <qt> <output> <qt-cli>`, then repeat using
`--page` and `--page --revoke` with separate output folders.

### Compose outline recheck after the toolbar change

The current 1320 × 880 Compose fixture opens Markdown from the shared toolbar target in `sdk/qt_xvfb.py`. A previous click missed the button and left the test editing the formatted heading. The normal release executable then completed the source checks after the coordinate fix, but could not report incremental parsing. The comparison now refuses an executable without the two outline diagnostics before creating any partial results. Calibration still works with a normal desktop. The incremental runs must also log actual tree reuse.

[Six optimized Linux runs](workspace-examples/compose-outline-timing.json) with probe `0637bf522df5` used the command above with a release CLI `ebe644a4c739`. Each run matched seven pairs of typed and erased characters in the 1,111,658-byte draft. The open Outline also had to show the edited and restored heading. All six saved the five-character burst, restored the exact original bytes and made no assistant request. The two incremental runs each reported 18 reuses. The regular release binary was restored and its SHA-256 verified after the comparison.

Excluding each warm-up pair, the median visible edit took 56.1 ms with the outline closed, 66.5 ms with CommonMark and 83.5 ms with incremental parsing. Median heading restoration took 409.5 and 377.4 ms respectively. A concurrent release build overlapped the first half and even the two closed runs varied from 35.7 to 74.2 ms median. These are functional checks on a shared host. They do not establish a parser speedup. Keep CommonMark as the default.
