# Harlowe 3.3.9 in Novelist

Make **Harlowe 3.3.9** a first-class Twine format in Novelist. An author can open a Harlowe story, edit its native source and passage map, play and debug it with the pinned Harlowe runtime, publish playable HTML, and continue editing in either Novelist or Twine. This applies to existing Harlowe stories and new interactive fiction created in Novelist. Use the runtime bundled with the stock Twine 2.12.1 reference distribution. Twine introduced Harlowe 3.3.9 in its 2.9.0 release. [Twine 2.9 release notes](https://twinery.org/reference/en/release-notes/2-9.html) · [Twine 2.12.1 release](https://github.com/klembot/twinejs/releases/tag/2.12.1) · [Harlowe 3.x language manual](https://twine2.neocities.org/)

Use the upstream runtime for the full language in Play, Test and published HTML. Keep native source editable for every Harlowe construct. The compatibility matrix must state which constructs also have structured controls, exact source navigation, or static analysis. The author can immediately open the relevant source whenever the editor cannot safely resolve a construct.

## N9f.1 · Preserve and edit Harlowe source

- Route exact format and version through the shared Twine source model. Create Harlowe stories in the existing Twine workspace and open Twee, multi-file Twee, published HTML and selected stories from Twine archives. Keep imports inert. Show the exact declared version and give actionable status for other versions, missing runtimes and malformed packages. Preserve the existing SugarCube and explicit static conversion workflows.
- Reuse the shared draft, recovery and three-way reimport machinery. Preserve IFID, start passage, native markup and scripts, stylesheet, tags and tag colours, passage names and layout. Keep host passage identities and source locations stable across editing, renames, reordered input and external round trips. Verify unchanged content at the source level with container-specific normalization documented for Twine HTML and Twee.
- Offer passage creation, start selection, map position, tags, direct source jumps, source editing, undo and recovery. Show static links, conditional references and computed targets distinctly. Rewrite only provable references in a reviewed rename. Show unresolved references for inspection with the affected source ranges. Check drafts, conflicts, stale and cancelled actions, Unicode and revocation of the current project's grant.

Reuse the [source model](../crates/qt-novel/src/twine/source.rs), [source editor](../crates/qt-novel/src/twine/edit.rs), [reimport](../crates/qt-novel/src/twine/reimport.rs) and [map operations](../crates/qt-novel/src/twine/arrange.rs). The SugarCube compiler checks in those entry points need format-aware dispatch.

## N9f.2 · Play, debug and publish the pinned format

- Verify the upstream runtime artifact's identity, version, checksum and distribution terms. Use the same pinned runtime for Play, Test and publication. Test from the start and from a selected passage, following stock Twine Test semantics. Preserve native history and undo, story-defined save slots, restart, and session-storage behaviour. Scope player data to the story, project and playtest context. Report save incompatibility after source changes, consistent with what the runtime can restore.
- Surface Harlowe runtime errors, the current passage and visible choices in the in-workspace player. Offer author-only runtime inspection for story and temporary variables and rendered passage history. Bind source jumps and observations to the running draft revision. Run custom story scripts only at playback in the isolated player. Keep the player separate from the editor, project files and credentials. Route media and external resources through the host's existing explicit asset rules. Verify browser confinement, profile isolation and revoked access.
- Publish a reviewed HTML file with the exact runtime, story styles and approved packaged assets. Verify offline use in a fresh browser and list any external dependencies before export. Include the native passage source in the standard Twine story data so the story can be reopened for editing. Keep private project notes, recovery records, assistant context and player saves out of the artifact. Confirm preview and publication use the selected revision and that failed publication leaves the prior file intact.

Reuse the [publication code](../crates/qt-novel/src/twine/playable.rs) and [isolated browser](../crates/qt-app/src/manuscript/sugarcube/player/browser.rs). The existing player transport is reusable. Its SugarCube runtime probes, frame and controls need a Harlowe adapter.

## N9f.3 · Verify an edited round trip in stock Twine

Start with [The Signal at Bracken Pier](../crates/qt-novel/tests/fixtures/harlowe-roundtrip.twee). Two choices reach Signal Gate with different state. The lantern and a signal counter determine access to one ending. A conditional hook displays route-specific prose. A reveal link changes text within the same passage. The startup and footer passages initialize state and expose a native save slot. The story also checks a temporary threshold, a loop and native undo.

1. Import the original into a fresh stock Twine 2.12.1 library. Confirm Harlowe 3.3.9, IFID, Quay as the start, and the map metadata. Run both paths in Twine Play and from published HTML offline. Capture visible prose, available choices, state effects, revealed text, history and save/load outcomes.
2. Open the original Twee and Twine-published HTML in an isolated Novelist workspace. Check the original paths in the in-workspace player. In Novelist, change the unlock threshold from two signals to three and revise the sentence to “The lantern shines above the café.” Check the source diff and play again. Export edited Twee and playable HTML to fresh paths.
3. Import the edited Twee into stock Twine, rerun the paths and observe the third-signal gate on the lantern route. Replay the edited QT HTML offline and reopen it in Twine. Export Twee from Twine, then compare and reimport it into the existing Novelist story. Confirm the same story and passage identities, authored changes, both paths, undo, slot resume and restart. Include a conflicting change to verify the review flow.
4. Record the runtime hash, input and output hashes, versioned traces, exact changes and test commands. Check that project-private test markers and playtest saves are absent. Test unchanged SugarCube fixtures as a regression check.

### Stock reference evidence

The original and Twine-returned Twee reproduced all 16 observations in stock Twine 2.12.1 Play and in separately opened offline HTML. The trace covers both routes, the hook reveal, slot save and load, native undo, session reload and native restart. A separate check edited the threshold and café sentence directly in a test copy of the Twee to verify the 18-observation control. The desktop runs below record edits, playback, publication and reimport through Novelist. [Original trace](../crates/qt-novel/tests/fixtures/harlowe-stock-reference.json)

The reference distribution's `story-formats/harlowe-3.3.9/format.js` SHA-256 is `803a0d9d4fb8c3c1c99eaf16f37db6feaad72e36fc7e5f6c5a168465419895f3`. Use the [stock Twine and Playwright setup](novelist-sugarcube-roundtrip.md#stock-reference-run), the [Harlowe checker](../sdk/check-harlowe.cjs) and a fresh output directory for each run. Pass `3` as the final argument for the edited gate.

```sh
NODE_PATH="$PWD/target/twine/node_modules" node sdk/check-harlowe.cjs \
  crates/qt-novel/tests/fixtures/harlowe-roundtrip.twee \
  target/harlowe-reference http://127.0.0.1:18779/
```

## N9f.4 · Qualify full support

- Verify native authoring, playback and publication against a second, broader author-owned or original Harlowe story. Cover named and hidden hooks, scoped variables, arrays, datamaps and datasets, custom macros and lambdas, dynamic links, includes and storylets, render tags, input and timed events, styling, local media and reviewed story scripts. Exercise both the Play and Test modes, including conditional diagnostics and multi-step route traces.
- Integrate references and diagnostics with the passage map and source editor, using the same revision checks as the manuscript outline. Connect observed route and reveal events to Story Memory, keeping the reader's disclosed context distinct from author-only evidence. Review assistant-proposed prose or logic changes as native diffs before applying and replay the affected routes.
- Publish a Harlowe 3.3.9 support matrix for source fidelity, authoring and map operations, runtime behaviour, exports, and the limits of source analysis. Mark N9f complete only once the edited stock round trip and the broader compatibility run pass and the supported boundaries are visible in Novelist. Baseline reference results are independent of the Novelist gates.

## Bracken Pier source check

In isolated Write, open **Twine · SugarCube & Harlowe → Open story** on a scratch copy of the fixture. Select **Signal Gate**, replace threshold 2 with 3 and change “glows by” to “shines above”. Undo restored both lines. After reapplying them, **Export Twee** produced only the intended two-line diff. The [map](workspace-examples/harlowe-map.png) showed the self-loop and two outgoing targets. **Inspect references** selected and copied exactly `Open` in the link-goto macro after a fix to the source button.

After forced termination, **Recover draft** restored the edited passage and the export baseline. Run `node sdk/check-harlowe.cjs edited.twee stock http://127.0.0.1:18369/ 3` against the local stock 2.12.1 web release. Play and offline stock HTML agreed at all 18 observations. The IFID, start, tags, merge colour and position matched. Neither output contained the adjacent private marker. In **Reimport changes**, check **Compare against last Twee export**, select returned.twee, then **Compare with draft → Apply to draft**. The [review](workspace-examples/harlowe-return.png) showed reordered passages and metadata. Signal Gate stayed selected with both edits. The independent check below also covered QT-produced HTML.

| Artifact | SHA-256 |
|---|---|
| Original fixture | `8867fe2bdfa1dbde84f748368eab2dd4ad5c706e8b635140f38f48b7c453ff87` |
| Desktop edited Twee | `a314de23aa5d94917a84c07b6389e0e133985b35b0b22c23ab29df37b3b66c9f` |
| Stock returned Twee | `2cbd782342f8218e1aaf8700c5c1d0da7aa7bc2fce48ddd400398478337b181c` |
| Stock HTML | `d2b5d67b7885dd4c7af895e5a6cdac62d7047262e707bdfc5de7e41a6773a8a3` |
| Stock trace | `6da7c4b8c2d0b3fdde83daa494141abd4bb4b347bf05009ed4342bba3126f5e5` |

An independent Linux Write session reproduced the two-line export and all 18 stock observations. Applying the returned Twee kept all six passage identities and the Signal Gate selection. A second comparison prompted for the conflicting Gate edit. Choosing the local version also applied the incoming change to Open. The original and incoming files retained their bytes. A private project marker was absent from the Twee and HTML artifacts.

Write also published the reimported draft. Stock Twine reopened the QT HTML, and the two stateful routes reproduced all 18 observations in offline Chrome. The in-app player reached Open after the third signal.

## Glass Observatory compatibility check

[The Glass Observatory](../crates/qt-novel/tests/fixtures/harlowe-compatibility.twee) exercises startup, header and footer passages, named-hook reveal, timed prose, includes, arrays, datamaps and datasets, a custom typed macro, a lambda, and storylet gating with a checkbox, text input and dropdown. It also tests a computed destination, story CSS, a story script and an embedded image.

The [compatibility checker](../sdk/check-harlowe-compatibility.cjs) compares six observations in stock Twine Play, Test and offline Harlowe HTML. It also accepts a QT HTML publication as a fourth argument. The six observations cover entry, the locked desk, the revealed margin, the unlocked desk, the night report storylet and the computed destination.

In isolated Linux Write, the expanded player accepted the call sign, shift and clearance and reached Dome through the computed link. The route review showed separate Desk observations before and after revealing the margin. Revoking the test project's Novelist grant stopped playback. The HTML exported from Write matched the six stock observations.

In a separate publication probe, replacing the embedded image with a reviewed local PNG and adding a local PCM WAV produced self-contained HTML. Offline Chrome decoded both assets and applied native `font-family: serif` CSS. Changing the WAV invalidated the approval. The SugarCube Lantern Gate HTML from the same build still matched stock Twine across all 12 reference visits.

```sh
NODE_PATH="$PWD/target/twine/node_modules" node sdk/check-harlowe-compatibility.cjs \
  crates/qt-novel/tests/fixtures/harlowe-compatibility.twee \
  target/harlowe-observatory http://127.0.0.1:18779/ path/to/observatory.html
```

## Harlowe 3.3.9 compatibility matrix

In Write, open **Manuscript → Twine · SugarCube & Harlowe**. The Harlowe support disclosure describes the boundaries below. **Review Harlowe story** lists scripts, packaged files and potential external resources before Play, Test or export.

| Area | Available in Novelist | Boundary |
|---|---|---|
| Story source | Create or edit exact Harlowe 3.3.9. Open Twee, multiple parts, Twine HTML and selected archive stories inertly. Edit native macros, hooks, scripts and styles. | Other versions stay inspectable. Re-export produces a fresh file. The original Twee bytes remain untouched. HTML decodes entities, stores scripts and CSS separately and can normalize order, whitespace and metadata. |
| Structure | Passage creation, positions, start, tags, source undo, draft recovery, reviewed reimport and rename. | Editor controls cover structure. Macro expressions, conditions, state changes, lambdas, data structures and storylets use native source. |
| Navigation | Inspect references selects literal wiki targets and recognised literal macro arguments including go-to, link-goto and display. The map marks hook context. Rename previews affected lines and unresolved ranges. | Hook context does not prove reachability. Computed and ambiguous targets stay source-backed. Unknown syntax and script-generated links can escape detection. No complete Harlowe parser or static type checker is claimed. |
| Play and Test | The [pinned upstream template](../crates/qt-novel/vendor/harlowe-3.3.9/README.md) drives both. Start Test at the story start or selected passage. Use **Open passage source** for the active passage. In Test, **Find expression in source** searches for the exact error title across the reviewed passage bodies. | Use installed sandboxed Chrome or Chromium on Linux. The [Windows source](novelist-sugarcube-roundtrip.md#windows-private-player) uses system-wide Chrome. The [macOS player](novelist-sugarcube-roundtrip.md#macos-private-player) uses a browser in `/Applications`. Packaged Windows and native macOS playback remain unqualified. Published HTML runs separately in the reader’s browser. |
| Interaction | [Docked story](workspace-examples/harlowe-player.png), expanded view, clickable and keyboard-accessible choices, [form controls](workspace-examples/harlowe-controls.png), native prompt, Tab and Enter, Back, reload, restart and story-defined save/load. | The player captures frames on demand by default. **Interact directly → Live view** samples delayed effects while the viewport is visible and the window has focus. Standard captures stop at 2,048 pixels high. **Interact directly** uses a scrollable 640 CSS pixel viewport and supports scripted widgets, including the slider and text field tested below. The player is muted. Timing-sensitive gestures, continuous animation and general browser parity remain unqualified. |
| Debugging | Story values, summarized collections, native error text, visit history and Test-only scoped values from the Harlowe debugger. | This is a bounded readout of the current frame. Harlowe supplies no authoritative error offsets. Choose among up to 32 exact matches or search for the enclosing expression. The map can return to the chosen match. Missing expressions require manual inspection. A match alone cannot establish where generated code originated. Complex object editing and the full stock debugger UI remain outside this inspector. Test from here cannot reconstruct earlier choices. |
| Passage proposals | **Review passage proposal** offers a local paste or an explicitly previewed isolated request. Compare the proposed replacement with the working source, revise or discard it, then **Apply to draft**. | One passage only. No script or stylesheet proposals. The assistant receives no tools, other passages, conversation history, runtime variables or route evidence. A fresh story review and manual Test are required to check the affected route. |
| History and privacy | **Review route for Story Memory** shows rendered prose and choices at each captured visit, including same-visit reveals. Undo removes later visits. Restart clears the route. Changing source or losing the grant stops playback. | The transcript is a private preview for one reviewed draft, bounded to 2 MiB, 64 visits and eight snapshots per visit. It carries no variable table or hidden source into the manuscript ledger. Captures are observations, not approved facts. A [replay pin](#private-route-replay) keeps fingerprints. An optional [private interpretation](#private-interpretations) adds only author-entered fields and approval status. No automatic transfer to the assistant. Closing the player destroys its temporary browser profile and slots. |
| Publication | Native CSS, author scripts and static local PNG and canonical PCM WAV references can travel in offline HTML. Reviewed URLs become data URIs in published story data. PNGs are decoded and re-encoded. Source and media changes invalidate review. | Static discovery covers simple CSS url expressions and quoted src on img, audio and source. The host only reads supported visible relative paths. The guard tests reject hidden paths, parent traversal and symlinks and check that a mixed-case closing style tag stays inside CSS text. Each input is limited to 4 MiB. The **entire passage after embedding must fit 64 KiB**. Packaged CSS is limited to 4 MiB, embedded media to 12 MiB and HTML to 16 MiB. Reopening HTML retains embedded data, not the old filesystem paths. Dynamic or external dependencies require separate browser verification. |
| Execution boundary | The private profile uses a browser pipe, a synthetic origin, denied downloads, restricted requests and a sandboxed document. Script execution starts at playback. | The standalone artifact includes author code, source and story data. Review dependencies before distributing it. QT's private browser restrictions do not travel with the export. |

### Verification notes

The Linux desktop opened the locked Desk in the default Write dock. The available-width capture kept text legible while the margin, timed bell and choices were visible. Expanding the player and opening passage source returned to Desk. A separate Test run stopped when a byte was appended to the isolated source. The browser regression checks a native prompt with the name Zoë, keyboard Enter, denied popup creation, scoped `_bright` inspection, and separate slot storage between Play and Test.

The edited desktop Bracken HTML SHA-256 was `3918435188a5b8f49177a713aafc9de97782f4037f85dbef0a5752348dc1be50`. The six-observation Glass desktop run produced `d693b3a6edcd157d7dfb072d820f90f939fbd238801fcd912491485822cb7437` before the fixture's calibration PNG changed. Reproduce against a matching input revision. The [edited Bracken trace](../crates/qt-novel/tests/fixtures/harlowe-edited.json) records the exact source digest.

Run the opt-in browser checks on Linux with a sandboxed browser. Point QT_HARLOWE_STOCK at a fresh original Bracken stock checker output directory.

```sh
cargo test -p qt-novel --test twine_harlowe --test twine_theme -- --include-ignored
cargo test -p qt-app manuscript::sugarcube::player -- --ignored --test-threads=1
```

### Direct interaction and Test navigation

A fresh isolated Write profile opened the original stock Twine HTML at Quay. Taking the lantern and choosing **Signal again** twice exposed [Unlock at two signals](workspace-examples/harlowe-original-html.png) with the original café sentence. The HTML remained byte-identical. This provides a desktop comparison for the edited three-signal trace.

In [the Instruments fixture](../crates/qt-novel/tests/fixtures/harlowe-instruments.twee), **Interact directly** kept the same private browser session. Hovering, clicking, pressing Enter and dragging the slider produced [Lens rotated and Aperture 93](workspace-examples/harlowe-instruments.png) in the scaled dock. **Scroll down** reached [the ship signal](workspace-examples/harlowe-signal.png) below the first viewport. Returning to [Standard view](workspace-examples/harlowe-standard.png) retained the Étoile entry and instrument state. The browser check also verifies pointer exit, rejection of out-of-bounds input, popup denial and navigation back through a standard choice.

Pause over a target for 320 ms to hover. On-demand drags replay up to 64 points on release. Live view sends the press before release and samples movement while held. Use **Text and keys** to send text to a focused control. The player forwards explicit actions and refreshes on demand. For continuous gestures or precise timing, check the standalone story separately.

Test showed the generated error `(print: 5/0)` separately from [the enclosing expression](workspace-examples/harlowe-enclosing.png). Searching for the latter selected exactly `(print: "(print: " + "5/0)")` after Unicode prose. A repeated type error offered [Quay and Closed](workspace-examples/harlowe-ambiguity.png). Choosing Closed selected its second line. The [map marker and Last Test match](workspace-examples/harlowe-map-match.png) allowed a checked return to the selected Quay expression. Editing the source cleared the marker. Diagnostic choices are private search results and carry no authority to change manuscript facts.

### Final desktop checks

In a separate scratch Bracken copy with a native prompt, **Apply text → Story keyboard → Enter** produced [Welcome Zoë.](workspace-examples/harlowe-prompt.png). On the map, **Properties → Rename and update links** opened the [review](workspace-examples/harlowe-rename.png). Cancelling left Signal Gate in place. Applying the same proposal changed both incoming Quay references and the self-loop to Ferry Gate. **New passage → Create** selected Zoë. The recovery snapshot contained the new Unicode title, original positions and three rewritten references. A new map node may start outside the visible scroll area in the narrow dock. The passage strip still exposes it.

### Runtime expression and proposal verification

On the isolated Linux desktop, Quay displayed Closed in a scratch copy of Bracken Pier. Closed had unsaved text beginning with “Café 🌊” followed by `(print: 2+"x")`. **Test from start** showed a [type error in Quay](workspace-examples/harlowe-diagnostic.png). **Find expression in source** reopened [Closed with the exact expression selected](workspace-examples/harlowe-expression.png). Copy returned exactly the expression. The browser regression also checks ambiguity and disappearance, and excludes the diagnostic from route prose. The lookup searches text only and never interprets a story-provided offset, path or command.

On reopening the recovered draft, **Review passage proposal → Preview request** showed the instruction, passage name and complete working body. A loopback OpenAI-compatible fixture asserted two messages, no tools and the exact JSON payload for Closed. It returned a deterministic replacement. This checked the isolated request and response path without contacting an external model. **Apply to draft** accepted the [native source change](workspace-examples/harlowe-proposal.png) from `(print: 2+"x")` to `(print: 2+3)`. After a fresh review, [Test from start showed 5](workspace-examples/harlowe-replay.png) in Quay and preserved both choices. The scratch Twee bytes stayed unchanged.

On restart the corrected draft recovered. With the local provider stopped, pasting a second proposal showed a diff against the recovered body. Changing the backing Twee after review caused **Apply to draft** to refuse the stale change. Cancelling kept the prior correction. The regression test also rejects unsolicited JSON fields, empty replacements, new passage headers, unreviewed application and replies to a changed source.

```sh
cargo test -p qt-app manuscript::sugarcube -- --include-ignored --test-threads=1
```


### Final Linux verification

The Linux desktop build passed with the media guards, direct controls, diagnostic navigation and coordinator shutdown fix. The final Linux rerun with `RUST_TEST_THREADS=1 cargo test --workspace --locked -j6 --no-fail-fast` passed 1,392 tests with zero failures and 19 ignored. It covered media embedding, hidden and parent path rejection, stylesheet boundaries, private route pins and the previously intermittent Subagents directory lock and restart test. Formatting and all-target Clippy with warnings denied passed on this snapshot. Separate opt-in runs passed 11 Harlowe, four theme and eight player and proposal tests. These counts overlap the workspace suite.

The compatibility evidence covers the Linux matrix above. A replayed match can now carry one [private author interpretation](#private-interpretations). The manuscript ledger and reader-facing material remain separate. No author variables, hidden passages or inferred facts are promoted by route review.

### Private route replay

In **Play → Review route for Story Memory**, inspect the visit list and choose **Pin reviewed route**. Replay the same steps after reopening the draft and review again. In isolated Linux Write, taking the lantern and reading the sign at Signal Gate [matched after a full restart](workspace-examples/harlowe-pin.png). **Signal again** added a [distinct visit](workspace-examples/harlowe-divergent.png) and showed a different sequence. **Forget pinned route** removed the record. The original HTML remained byte-identical.

A pin stores a version and three digests under the agent home's story-memory directory. They identify the project, relative path and IFID together, the reviewed revision including local asset hashes, and the ordered observed passage names, prose and visible choices. The raw transcript stays in the disposable session. A changed revision and a changed sequence have distinct messages. Review runs again on the worker before replacement, including the current grant and assets. An intervening reveal, changed pin or changed source prevents a stale save. Test mode, truncated captures, missing visits, runtime errors and evicted states cannot create pins.

The check compares captured observations. Timing, user-entered text or random events can produce a different sequence on the same path. This does not replay inputs, certify unseen transitions or grant reader disclosure. The Glass Observatory browser regression excludes an opacity-zero clue and button. The original and edited Bracken traces still match stock inline spacing.


### Reviewed passage matches

After pinning a full Play route, open **Review passage evidence**. QT offers
up to 64 matches from the first 64 lines of each visited passage. A candidate
is a plain line of 8–512 Unicode characters, unique both in the passage draft
and in the visible prose at that state. A match cannot establish which
expression produced the text. Test sessions and incomplete captures are
ineligible.

**Approve passage match** adds one private association to the pin. Only the
visit and state numbers, source character range and passage and quote hashes
are added. The reviewed story, assets, route, grant and previously saved record
are checked again. The author can remove the association separately or forget
the whole pin. No story text, runtime variables or reader permissions transfer
to the manuscript ledger or prompts.

Linux build `8cc87662` passed `sdk/check-twine-discovery.py --evidence`.
A fresh Novelist installation opened Bracken Pier, approved the first 21
characters at Quay, recovered the draft after restart and resolved the same
text on replay. Removing the match retained the pin. The source stayed
byte-identical. A different route cannot resolve the match.

### Private interpretations

After **Approve passage match**, choose **Add to Story Memory**. Name a property and write your interpretation of the visible passage. **Stage memory** saves it for review. Check the displayed visit, state, passage and exact quotation before choosing **Approve memory**. The interpretation is for the author only. It makes no assertion about which macro produced a line or what a character knows.

One interpretation can be saved with the current route in the agent home. This optional version 2 record contains the property, value and approval state along with the original fingerprints. The property is limited to 128 UTF-8 bytes and the value to 1,024. No automatic quotation, transcript or variable table is copied. Older builds can still use version 1 pins but cannot read version 2. Both Publishing and Story Context must be active in the same package.

After restarting, play the same passage sequence and reveals, then choose **Review route for Story Memory**. The interpretation is visible only if the story revision, local assets, visible sequence and exact passage match still agree. A different route can remove a stale note without seeing its text. **Remove memory** permanently deletes the interpretation and keeps the passage match. Remove the note before replacing or forgetting the pin.

### Checking what leaves the private route

On Linux build `febd24c775cc`, the isolated desktop approved a property and interpretation against Quay in Bracken Pier. A second launch recovered the same draft, replayed the passage and [showed the approved interpretation](workspace-examples/harlowe-disclosure/replay.png). The fixture then added a two-scene manuscript to the same project and launched QT with the same private home. The author [reviewed the reader context for Fog](workspace-examples/harlowe-disclosure/review.png) and explicitly sent it to a loopback provider. No request was sent during approval or replay.

The [single captured POST](workspace-examples/harlowe-disclosure/requests.json) contains exactly the working passage and the approved Lantern summary as story sections. It includes no tool definitions, claim property, interpretation, Quay passage or Bracken Pier title. The [receipt](workspace-examples/harlowe-disclosure/privacy.json) records that the approved private record remained byte-identical and neither claim field appeared in project files. Run `env -u DISPLAY -u WAYLAND_DISPLAY python3 sdk/check-context-reasons.py "$QT" target/route-privacy "$CLI" --route-privacy`.

A separate Rust regression in `crates/qt-novel/tests/story_context.rs` uses a real Bracken source and review revision with synthetic route and evidence fingerprints. It stages, approves and reopens the record, verifies the linear ledger is empty, checks reader and character prompts against their respective allowed facts and checks the reader manifest, manuscript files, interactive book HTML and standalone Harlowe HTML. The published Harlowe story reopens with its original IFID. This is API coverage for the exports. The desktop run exercised the approved note and actual reader request.

Owner497 repeated approval, restart, exact replay and reviewed send on the packaged Linux build `4f4eae105d37`. The [fresh receipt](workspace-examples/harlowe-direct-text/privacy.json) shows one request, unchanged private storage and no private markers in the project. Its captured request matched the [earlier request](workspace-examples/harlowe-disclosure/requests.json) byte for byte. The same workspace run passed `approved_twine_route_memory_stays_out_of_linear_context_and_publication`. The author-only interpretation remains separate from linear Story Memory.

### Continuous motion

In Harlowe Play or Test, choose **Interact directly → Continuous** to follow animation. Uncheck it to inspect the current frame. The browser clock keeps running. **Live view** remains available for slower changes. Only one option can be active. Both start off and reset when leaving direct interaction.

QT requests up to 20 passive captures per second in Continuous and up to four in Live view. The player waits for the previous capture before requesting another. Passive requests stop when the window loses focus or the story leaves the visible viewport. Input can request a separate frame. During a drag, queued movement and due captures take turns so a slow screenshot cannot indefinitely postpone motion. The worker still checks the package, draft and reviewed assets. The usual route observation limits apply. Brief states can be missed.

In isolated Linux Write on build `2fea54dfc625`, a fixture changed the blue channel of a magenta square on each browser animation frame. The probe located the square in [QT's viewport](workspace-examples/harlowe-continuous/continuous.png) and read its pixels about 60 times per second. [Raw observations](workspace-examples/harlowe-continuous/continuous-samples.json) measured 12 visible changes in three seconds for Live view and 30 for Continuous. Both pause and window focus loss showed zero changes in 1.5 seconds. Resuming and refocusing each showed 30 changes in three seconds. The player [accepted Signal again](workspace-examples/harlowe-continuous/after-signal.png) and [stopped on revocation](workspace-examples/harlowe-continuous/revoked.png). Earlier in the same build, the first three-second resume sample measured 26 changes. These are displayed changes on a virtual X11 window, not physical refresh measurements or a guaranteed rate.

Run `env -u DISPLAY -u WAYLAND_DISPLAY OMP_THREAD_LIMIT=1 python3 sdk/check-harlowe-live.py "$QT" "$CLI" target/continuous --live --continuous`. The same build separately passed the existing Live view quick drag and timed hold tests.

#### Pointer movement between captures

The [first timing run](workspace-examples/harlowe-continuous/drag-before.json) caught duplicate movement in two of three 70 ms drags. The [story counters](workspace-examples/harlowe-continuous/drag-before.png) showed two pressed movements from one 40-pixel move. When the press acknowledgement spanned UI passes, the release position was compared with the last point sent to Chromium even when a newer point was already buffered. The player now compares with the most recent queued point. This also preserves a genuine movement back to the press position. The focused Rust regression checks both cases.

On build `89466b010539`, [the first retest](workspace-examples/harlowe-continuous/drag-first-retest.json) stopped before the final navigation check because OCR read inconsistent timestamps in trial 2. The [rendered clocks](workspace-examples/harlowe-continuous/drag-first-retest.png) show one movement in each trial. The probe now accepts a fallback reading of the intact clock panel only when two scales agree and the timestamps are ordered. The [repeat motion check](workspace-examples/harlowe-continuous/final-samples.json) showed 12 changes in Live view and 24, 30 and 29 in the Continuous, resumed and refocused three-second intervals. There were no changes in either paused interval. Navigation, subsequent input and revocation passed again.

A [second retest](workspace-examples/harlowe-continuous/drag-second-retest.json) had [one movement in all nine screenshots](workspace-examples/harlowe-continuous/drag-second-retest.png), but trial 5 failed OCR. The timing fixture now displays a checksum-protected black-and-white grid beside the human-readable clocks. It repeats the same sequence number, pressed move count, timestamps and positions. The probe reads only QT window pixels. Each observation records its read method, with OCR retained as a fallback.

On `89466b010539`, [all nine trials](workspace-examples/harlowe-continuous/drag-after.json) used the [visible grid](workspace-examples/harlowe-continuous/clock-grid.png). Each recorded a single 40-pixel pressed movement between the press and release, followed by successful story navigation and revocation at the end of the run. Median absolute interval errors compare the browser event timestamps with XSync monotonic intervals.

| Requested hold | Move error | Release error |
| --- | ---: | ---: |
| 70 ms | 20.37 ms | 8.02 ms |
| 300 ms | 58.69 ms | 4.72 ms |
| 1,200 ms | 23.78 ms | 9.53 ms |

The largest midpoint and release errors were 59.67 and 29.68 ms. Keep precise timing open. Reproduce with the same command and `--live --continuous --hold --drag --timing`. This measures pointer timing in Continuous mode. It does not measure display latency or qualify a real-time simulation.

#### Held input during a screenshot

Linux build `51d069a31217` gives held input a separate acknowledgement while a direct refresh is pending. The worker checks for a queued pointer command during the wait for the browser's screenshot reply. It revalidates the grant and reviewed files before forwarding input. Only one passive capture and one press or motion can be outstanding, with room reserved for release. Other commands retain their order. The browser worker owns the pipe and keeps a screenshot response if it arrives before the nested input reply. A Unix regression forces this exact reply order.

In isolated Linux Write, the [first run](workspace-examples/harlowe-continuous/interleaved.json) and [repeat](workspace-examples/harlowe-continuous/interleaved-repeat.json) used the same fixture and command as [the previous build](workspace-examples/harlowe-continuous/drag-after.json). All 18 new trials read the visible clock grid and delivered exactly one held 40-pixel movement. Navigation and subsequent input worked, then revocation stopped each player. The table gives median absolute interval errors in milliseconds. Each pair lists the move followed by the release, measured from the press.

| Requested hold | Previous build | Updated build | Repeat |
| --- | ---: | ---: | ---: |
| 70 ms | 20.37 / 8.02 | 8.83 / 2.35 | 11.19 / 21.35 |
| 300 ms | 58.69 / 4.72 | 8.69 / 10.45 | 15.17 / 13.30 |
| 1,200 ms | 23.78 / 9.53 | 16.32 / 5.58 | 9.18 / 12.82 |

Maximum absolute move errors fell from 59.67 to 24.63 and 34.18 ms. Release maxima were 29.68, 25.51 and 35.53 ms respectively. The repeat had worse release errors at every duration. These small samples do not establish a deadline. Once a message starts arriving, the worker still reads it to completion before handling the next command. Image decoding and UI frame delivery can also delay input.

The browser transport compiled separately for Windows GNU x86-64 and for Intel and Apple silicon macOS. The Windows probe included the real private-directory helper. These were module checks only. Native desktop interaction remains unverified on those platforms.

The same build passed the Live view hold and Escape cancellation checks. Its [motion samples](workspace-examples/harlowe-continuous/interleaved-motion.json) counted 32, 31 and 34 changes in three seconds during Continuous, resume and refocus, 12 in Live view and zero while paused or unfocused. Each run still accepted story input and stopped on revocation.

#### Fragmented screenshot replies

Build `a7b4695d63c9` keeps partial browser messages in a shared buffer. While waiting for a passive screenshot, the worker checks for held input between chunks, even during a sustained stream. A nested pointer command can complete the screenshot and retain it for the outer wait. The 4 ms polling interval is a scheduling choice. It cannot guarantee a delivery time through the browser, image decoder and desktop.

The Unix regression sends the first 17 bytes of a screenshot reply and waits for a pointer move before sending the rest and the motion acknowledgement. Both that test and the original complete-message test passed. A separate pipe probe accepted a 16 MiB message including the delimiter, rejected one extra byte and rejected EOF before the delimiter. Both macOS targets and Windows GNU passed module compilation. The MacBook SSH connection timed out.

The [Linux run](workspace-examples/harlowe-continuous/fragmented.json) and [repeat](workspace-examples/harlowe-continuous/fragmented-repeat.json) used `sdk/check-harlowe-live.py QT CLI OUT --live --continuous --hold --drag --timing` in isolated Write. Every trial delivered a single 40-pixel held move and ordered release. Each pair below is the median absolute error for move and release relative to press in milliseconds, three trials per duration per run.

| Requested hold | First run | Repeat |
| --- | ---: | ---: |
| 70 ms | 2.15 / 3.29 | 5.77 / 11.73 |
| 300 ms | 12.37 / 5.77 | 21.82 / 24.71 |
| 1,200 ms | 6.83 / 10.51 | 5.64 / 9.31 |

Maximum move errors were 20.51 and 26.25 ms. Release maxima were 25.77 and 27.55 ms. The separate Live view Escape check passed. All three runs accepted subsequent story input and stopped on grant revocation. These runs measure browser event intervals against XSync. They cannot establish physical presentation time or prove how Chromium split any particular screenshot.

A separate [native Windows trace](workspace-examples/harlowe-continuous/windows-drag.txt) used the same browser module (`c7091e195695`) on dell in an MSVC debug harness with headless Chrome 159. QT generated the Bracken Pier private player. The second fixture was SugarCube's Lantern Gate. The probe started at (250, 280), moved 40 pixels right from inside the screenshot callback, then released. All six trials starting with a cleared browser selection recorded down, held move and up. At 800 × 640, the first Harlowe drag selected “ast” in “Walk past”. An initial assertion expecting another mouseup on a repeat drag failed, including after two animation frames. Retaining that selection in an additional trial confirmed native text dragging emits dragstart, pointercancel and dragend. The player leaves this browser behavior intact. Only the driver cleared selection between independent trials. This probe bypassed desktop controls and does not qualify packaged interaction.

### Live view

For a timed reveal, choose **Interact directly → Live view**. QT requests at most four background captures per second, with at most one waiting for a reply. User actions can request their own frame. If the window loses focus or the viewport scrolls out of view, passive sampling stops. Leaving direct interaction resets the switch.

Turning off the switch pauses sampling only. The browser clock continues to run. Short-lived states can fall between captures. Captured changes count toward the same route observation limits as manual refreshes. With Live view on, keep the mouse down on a control to let the story respond before release. A stationary hold refreshes the view without sending synthetic movement. While the button is down, QT keeps up to 64 recent pointer positions between captures. It sends the accumulated movement at the next live update or before releasing the button, whichever comes first. Movement after release is excluded. Batching preserves the order of retained positions but changes their timing. Check continuous animation and time-critical gestures in standalone playback.

While holding a control, Escape, losing focus or hiding the player ends that private session. This avoids completing a click in an unattended story. Reopen Play for a fresh session. A stalled capture loop also closes a held player if the worker receives no further command for one second while waiting for input.

On isolated Linux build `9aa0492c`, `sdk/check-harlowe-live.py --live --hold` exercised a scripted control in a disposable copy of Bracken Pier. The page showed [Beacon held](workspace-examples/harlowe-held.png) after its 1.2-second timer while the pointer was down, then [Beacon complete](workspace-examples/harlowe-released.png) on release. The separate `--cancel` run used Escape during the hold and reopened Play. Both proceeded to Signal Gate, accepted Signal again and stopped when the package grant was revoked.

On isolated Linux build `1f3f4013`, `sdk/check-harlowe-live.py --live --reveal` paused the pointer over **Read the sign** before clicking. Both on-demand and live playback revealed the ferry name, accepted **Signal again** and stopped after revocation. The separate `--live` run observed the 12-second reveal without further input. Hover and pointer exit now share the passive capture slot so the image stays clickable during capture.


### Windows native player verification

On dell the optimized MSVC QT test binary with Chrome 159 passed the private Harlowe trace, Glass Observatory controls, prompt and keyboard input, expression lookup, native-coordinate reveal, direct viewport and timed hold. Both SugarCube regression cases passed. The [receipt check](novelist-sugarcube-roundtrip.md) verifies these names and five text geometry tests. The checks ran headlessly. The [95dadd3a Windows packages](../PLAN.md#windows-release-from-dell) include this player. Interactive and packaged Windows and macOS playback remain open.


The Linux [quick drag check](workspace-examples/harlowe-drag.png) used `sdk/check-harlowe-live.py QT CLI OUT --live --hold --drag`. A test button in a scratch Bracken Pier detected a real pointer move with the primary button down. The previous build missed that crossing. The updated player also passed the stationary hold and Escape checks, returned to Signal Gate and stopped on grant revocation.

### Live drag timing

The Write player now forwards movement between captures. A held press or motion receives a lightweight acknowledgement, which frees the input slot without waiting for a new screenshot. The worker checks authority and source freshness on every command. It can still sample an active hold at up to four background frames per second. A release carries any remaining path and requests a full frame. If a press is waiting behind a capture, QT retains its origin. A completed gesture can be replayed when the release arrives before that capture finishes.

Run `python3 sdk/check-harlowe-live.py QT CLI OUT --live --hold --drag --timing` on isolated Linux. Each trial injects one press, one move of 40 window pixels while pressed and one release. The synthetic story reports event timestamps and handler times. The test compares intervals within each clock with the XSync observations. It does not compare the absolute origins of those clocks.

The [earlier capture](workspace-examples/gesture-timing/355-raw.json) on 75854d1cd4ac and [updated capture](workspace-examples/gesture-timing/359-raw.json) on 888ccae35c2c each recorded nine ordered gestures. Each duration has three trials. Figures are median absolute errors in milliseconds, using Chromium event timestamps relative to the press.

| Requested hold | Earlier move | Updated move | Earlier release | Updated release |
| --- | ---: | ---: | ---: | ---: |
| 70 ms | 38.83 | 12.71 | 4.65 | 3.09 |
| 300 ms | 100.83 | 19.36 | 38.71 | 7.50 |
| 1,200 ms | 196.75 | 12.43 | 4.39 | 19.37 |

The largest updated midpoint error was 21.79 ms. The largest release error was 31.49 ms. The long hold had worse release timing despite the earlier motion. The quick drag and subsequent story input passed separately, and revocation stopped playback. These results do not qualify continuous rendering, individual frame deadlines or timing on a physical display.

The two raw reports retain their original OCR. In the updated report the secondary handler clock reads 8,620 for [trial 1 down](workspace-examples/gesture-timing/timing-70-1.png) and 10,408 for [trial 2 move](workspace-examples/gesture-timing/timing-70-2.png) on the screenshots. OCR reported 8,626 and 10,468. Both primary event timestamps were correct. The table uses only the primary clock and XSync. A [second reading of all nine captures](workspace-examples/gesture-timing/359-clock-check.json) corrected those two handler values and confirmed the other readings. The harness checks both clocks for ordering and retries suspicious readings on individual lines.

### Repeat on the integrated desktop

On Linux build `020156bd26f1`, [the completed rerun](workspace-examples/gesture-timing/370-raw.json) read nine ordered gestures, each with one 40-pixel held move, and accepted subsequent input before access was revoked. Median absolute midpoint and release errors were 19.20 and 21.98 ms at 70 ms, 10.30 and 18.67 ms at 300 ms, and 21.70 and 15.23 ms at 1,200 ms. A [prior attempt](workspace-examples/gesture-timing/368-raw.json) saved nine ordered samples but exited with signal 15 before the final revocation check. It is excluded from those medians. Timing varies between runs and does not establish frame-accurate input or continuous rendering.

### Scrolling a long passage

In **Interact directly**, put the pointer over the story and scroll
vertically. Move the pointer onto the surrounding panel to scroll the
workspace instead. **Scroll up** and **Scroll down** still send a fixed
step to the middle of the story.

QT takes the vertical motion after egui has handled zoom and normalized
wheel units. It maps the pointer and distance through the displayed image
to browser coordinates. Horizontal input stays with the host. During an
outstanding scroll capture the player collects at most four viewport
heights of further motion. It drops pending motion if focus or hover is
lost. Existing pointer holds and drags retain priority. Chromium receives
only a bounded scroll at a point inside the private viewport. The same
worker checks the draft, assets and package grant before dispatch.

The earlier Linux package showed [the dock scrolling past its controls](workspace-examples/harlowe-wheel/before.png)
while the beginning of the story stayed visible. The regression uses an
isolated scratch copy of Bracken Pier with a long opening and a native
button below the fold. It checks the button, reverse scrolling, a second
descent, activation and loss of the workbench grant.

The owner395 Linux release passed with [Live view enabled](workspace-examples/harlowe-wheel/live-complete.png)
and [on demand](workspace-examples/harlowe-wheel/demand-complete.png). In each
run ten XTest wheel steps revealed the button, reverse motion restored the
opening, and a second descent and click produced “Wheel complete”.
[Revocation stopped playback](workspace-examples/harlowe-wheel/stopped.png).
The scratch source stayed unchanged and no novel.json appeared. The
[receipt](workspace-examples/harlowe-wheel/receipt.json) records the package
and executable hashes. The crop containing Back to passage matched byte
for byte at the opening, below the fold, after reverse scroll and after
activation in both runs. The crop excludes the changing refresh controls.

Run from the repository with the extracted desktop and CLI paths and a
fresh output directory for each run.

```sh
taskset -c 0-3 env -u DISPLAY -u WAYLAND_DISPLAY python3 sdk/check-harlowe-live.py "$binary" "$cli" "$out/live" --wheel --live
taskset -c 0-3 env -u DISPLAY -u WAYLAND_DISPLAY python3 sdk/check-harlowe-live.py "$binary" "$cli" "$out/demand" --wheel --no-live
```

Calibration runs overshot or clipped the target, and OCR missed the
original small button. The fixture now uses a larger button and ten
steps. One earlier run was interrupted under host resource pressure.
These isolated X11 checks cover synthetic vertical wheel events.
Physical trackpad gestures, timing under continuous playback and
packaged Windows and macOS interaction remain open.

### Waiting for delayed Chrome replies

On 30 December 2026 the Windows release `cd0b24e9` completed 5, 8 and 8 of the nine private-player cases during overlapping builds. The failures reported that the browser pipe had stopped responding. Two subsequent runs with no compiler active at launch passed all nine. The logs did not identify the delayed commands.

The revised player waits for pipe readiness within the existing twelve-second reply budget. Previously an eight-second blocking read could fail first. Each partial frame and nested pointer reply shares the original screenshot deadline. A closed connection ends readiness checks immediately. QT reports the command name without the story or evaluated script and never automatically repeats a pointer command. The separate write timeout and the ordinary four-second JavaScript evaluation limit are unchanged.

[Windows comparison](workspace-examples/harlowe-continuous/windows-reply.txt) used a single MSVC debug harness with the released and revised browser modules on dell in Session 0. Only the probe used an eleven-second evaluation timeout to isolate pipe behavior. In a fresh Chrome profile, return a unique value from a Promise after 9,000 ms. The released Bracken Pier player failed after 8.002 s. The revised player checked the opening passage and captured a 1024 × 640 frame before receiving the expected result in 9.009 s on both Bracken Pier and the SugarCube harbour fixture. The local harness and raw log are under `target/p5-rc/owner411`.

Linux covered an incomplete reply during a nested pointer wait, one dispatch only, closed-pipe startup, screenshot ordering and an unresponsive child. All nine private-player and five geometry checks passed by name. This reproduces a specific early timeout. The original concurrent-build failures still require a comparable loaded run. The published MSI and ZIP predate this change.

### Windows profile lifetime under load

On dell, the optimized test executable `a8bf0cd6b8e3` used the two revised browser files on top of release tree `cd0b24e9`. During an optimized QT build, the nine private-player tests passed 2/9 in 136.37 s and 7/9 in 134.80 s. The initial process launch took roughly 25 seconds. All 126 samples showed rustc. One 10.93 s sampling gap exceeded the intended six-second maximum. Across those runs, three Page.navigate calls, two Target.createTarget calls, one Browser.setDownloadBehavior call and one Runtime.evaluate call timed out. Both stock traces also found the profile directory after shutdown. The same binary passed 9/9 in 72.81 s after that QT build finished. A separate small harness was building during this last run, so it does not establish idle-machine performance. Raw logs are under `target/p5-rc/owner412/receipts`. The original release source directory was restored. All 16 temporary test profiles were removed from this isolated job after recording their count.

The follow-up pins the unique Windows temporary root against rename and deletion. After the browser job and pipe drop, the worker retries transient file access, sharing, lock and directory-not-empty errors on the private player subtree for up to two seconds. It releases the directory handle before the outer temporary directory is removed. A persistent lock can still prevent cleanup. The worker reports the error kind without printing the story or path. QT does not search other temporary folders for profiles.

A Session 0 MSVC test harness used the source files `browser.rs` (`1a25e7a02700`) and `windows.rs` (`1b003cf6f974`). It held a real file open for 150 ms, refused a parent rename and checked that an unrelated marker survived. It also checked an invalid runtime and captured Bracken Pier and Lantern Gate in private Chrome profiles. All three cases passed in 8.92 s and no profile remained. This exercises the actual browser modules separately from the installed desktop.

[Three repeats during compilation](workspace-examples/harlowe-continuous/windows-cleanup.txt) passed all three checks in 11.74, 10.72 and 10.39 seconds. Of 34 samples, 32 saw rustc and all three post-run counts were zero. The competing workload was a four-worker optimized build of the isolated harness. The earlier full QT build was heavier. The nine-case Windows gate remains open. The Windows GNU harness passed strict Clippy. A full GNU cross-check could not run because the Linux host lacked the MinGW C compiler. Linux formatting, strict workspace Clippy, 1,718 tests across 105 groups (39 ignored), nine named browser tests and five geometry tests passed.

### Interruptible player navigation

A newly opened story now has one 60-second budget for Chrome startup and navigation through passage readiness. Reload uses one 30-second budget. Each protocol reply consumes the remaining navigation time. Ordinary interactive replies still have 12 seconds and script evaluation keeps its four-second limit. Disposing the player interrupts a stalled reply at the next cancellation check. The browser checks at most 100 ms apart while polling for input. A readiness retry may also sleep 40 ms. OS process creation, writes and teardown are separate, so those intervals do not bound total close time. QT never retries a story input when a wait expires.

Linux passed seven browser transport tests including cancellation and shared deadline expiry, the nine named private player cases and five geometry checks. With the optimized Linux desktop `f8db066e30f5` and CLI `a0730e64065d`, `sdk/check-harlowe-live.py --live --reveal` on isolated X11 verified the native reveal, subsequent story input and permission revocation in both live and on-demand modes. The locked workspace suite passed 1,720 tests across 105 groups with 39 ignored before the additional research control. Formatting and strict Clippy passed.

For the native Windows comparison, the base was the frozen `cd0b24e9636f` release source. Three files changed under `crates/qt-app/src/manuscript/sugarcube`. The job checked SHA-256 for `player.rs` (`65ffbd8db96f`), `player/browser.rs` (`88c9900394fa`) and `player/browser/windows.rs` (`1b003cf6f974`) before building. These files are outside the earlier published Windows packages.

The first native run used optimized MSVC test executable `82ada818f3ec` in Session 0 on dell. The locked file case passed. During an optimized QT build, 9/9 tests passed in 73.43 seconds and 8/9 in 79.99 seconds. All 37 and 40 samples saw rustc, with 187.98 and 255.92 seconds of compiler CPU increase. No navigation or interactive wait expired. The second SugarCube stock trace found its private profile after shutdown. Windows reported an uncategorized removal failure. After compilation, 9/9 passed in 70.54 seconds. The remaining directory counts were 0, 1 and 1. After checking restoration of the release source, the isolated test profile was removed and the remaining count was zero. This failed the loaded cleanup gate. The OS code for the original failure is unknown.

A second build (`f14c5f23d216`, Windows transport `608b9db99290`) retried filesystem errors for four seconds and recorded numeric OS errors without paths. The simulated pending deletion and a real locked file passed. The first loaded run passed 9/9 in 74.54 seconds. The second passed 8/9 in 97.29 seconds, again failing the final SugarCube profile assertion. All 85 samples saw a running compiler. Three separate cleanup operations ended with Windows error 32 (sharing violation). After the build, 9/9 passed in 70.86 seconds. The profile counts were 0, 3 and 3. The release source was restored. After load subsided, the three remaining isolated directories could be removed, leaving zero. The test does not identify the process holding the locks.

The third build (`b90640eda818`, Windows transport `0370b29a7911`) tried a 30-second budget only for sharing and lock violations. It removed a file held for 4.25 seconds. During a heavier compilation, the first suite passed 9/9 in 389.82 seconds but left three directories. The second passed 8/9 in 187.51 seconds, failing Harlowe profile removal and leaving five cumulative directories. The largest sampling gaps were 27.37 and 6.68 seconds, also outside the six-second gate. The post-build suite passed 9/9 in 71.18 seconds, with the same five directories remaining. The original release directory was restored, the five isolated leftovers removed and zero remaining verified. The extended budget was reverted because it still left private data and could slow shutdown. The four-second version from the second run remains in source. The failure under contention remains open.

[Comparison receipts and compiler samples](workspace-examples/harlowe-continuous/windows-navigation.txt) include test names, timings, cleanup counts, hashes and CPU readings. The raw per-run logs are in `target/p5-rc/owner{415,419,420}/receipts` on the test host. Run `python3 sdk/check-private-player.py --windows-load DIRECTORY` on a raw comparison directory. The checker expects `build.log`, `results.txt`, `profiles.log`, `load.csv` and paired `.log` and `.err` files for `loaded-1`, `loaded-2` and `idle`. Each suite must pass by name with zero remaining profiles and no final cleanup error. Each loaded run needs at least ten samples, at least 90% compiler presence, no gap above six seconds and cumulative positive compiler CPU increments of at least half its elapsed seconds. These are host-wide load observations. All three real comparisons failed. Only a synthetic combination checked the success path. Negative checker fixtures included lost compiler activity, sparse sampling, failed tests, cleanup errors, malformed timings and a missing successful build. The single-suite flag checks test names only.

### Off-the-record story storage

A profile with a unique directory still has disk-backed Web Storage. In the Linux baseline, a short test that checked immediately after the stock SugarCube trace missed the write. Waiting seven seconds exposed the local save marker in the default profile's LevelDB log. Deletion of that directory can fail under Windows contention.

The private player now creates a dedicated off-the-record browser context and checks the blank target belongs to it before serving the reviewed HTML. Download denial applies both to the browser default and the new context. Failure to create or verify that context stops playback. The same context persists across reload and is disposable on pipe detachment. The surrounding process still uses an isolated temporary directory, which needs separate cleanup.

The stock SugarCube test performs its normal route including Restart, then writes two test values and checks both local and session storage after ordinary Reload and a seven-second delay. A native restart can intentionally clear session state. The test looks for the literal values in the default profile's local and session LevelDB logs and tables while Chrome is running. A fresh player must have neither value. This is a regression check for the observed write. It cannot exclude compressed data, OS paging, caches or all disk artifacts.

Linux research binary `007e0a0f8e73` passed all nine browser cases and five geometry checks. Optimized desktop `157df8357584` and CLI `0bd960b34ec5` passed the isolated Harlowe sign reveal, next action and permission revocation in both live and on-demand modes. The Windows job check now terminates remaining members of the player's own job and polls its active process count within the existing two-second budget. Kill-on-close remains enabled. A drained job does not prove that every filesystem handle has closed.

[Windows run 421](workspace-examples/harlowe-continuous/windows-navigation.txt) used the frozen cd0b24e9636f tree with only the three player overlays shown in the receipt. The optimized MSVC test executable was `38f4af637f71`. The concurrent x64 desktop and CLI build finished in 13m 39s with an LNK4099 warning about missing CRT debug symbols. This Session 0 run excludes the later composition changes and does not qualify the distributed binaries.

| Player run | Tests | Active compiler samples | Drained Chrome jobs | Profiles left at end, cumulative |
| --- | --- | --- | --- | --- |
| During compilation, first | 9/9 | 43/43 | 18/18 | 0 |
| During compilation, second | 8/9 | 47/47 | 17/17 | 3 |
| After compilation | 9/9 | — | 18/18 | 3 |

The locked-file test passed separately. In the second run the stock SugarCube trace failed at the profile removal assertion. Three deletions reported Windows sharing violation 32. All observed jobs reported zero active processes, so waiting for job drainage alone is insufficient. The handle owner is unknown. The combined receipt checker rejected the run. After the original release source was restored and its browser file hash verified, scoped cleanup removed the three test profiles and confirmed zero remained. Automatic removal under load remains open.

### Windows file sharing after browser exit

A native test-only probe requests delete access without deleting entries after the four-second removal budget. It checks at most 2,048 entries, skips reparse points and emits only counts. In run 425 on dell, the deliberate file and directory locks were correctly distinguished. The two real failures during compilation reported **16 and 12 individual files** denying delete access. Neither the working directory nor any child directory denied that access. All 17 browser jobs observed in that second suite reported zero active processes. A later independent exclusive-read probe found no conflict on the remaining 134 and 132 files. This later probe requests different access. It cannot identify the original handle owner or its exact release time.

The Windows loader check now also requires the named locked-file test and all 18 drained browser job records in each complete suite. A synthetic positive passed and 15 negative fixtures were rejected, including active, missing, extra, zero-total and failed job records, reported locks and a missing file-lock test. The single-suite checker still validates test names separately.

The follow-up implementation retains the original pinned temporary directory after an immediate access, sharing, lock or pending-deletion failure. A background thread retries only that player's subtree, starting at one second and backing off to 15 seconds for up to 15 minutes. At most eight such workers run simultaneously. The process must stay alive for recovery. A full worker limit, thread creation failure, permanent denial or application exit can leave files behind. Immediate cleanup failures remain visible in the original run and fail the loaded qualification even if recovery succeeds later. No global temporary-directory scan or next-launch deletion is performed.

[Run 425](workspace-examples/harlowe-continuous/windows-navigation.txt) used optimized MSVC test executable 19614d997547 and the three listed overlays on cd0b24e9636f. During a 14m 01s release build, 9/9 passed in the first run and 8/9 in the second. The stock SugarCube test failed immediate profile removal. All 42 and 47 respective samples observed the compiler. All nine tests passed after the build. Two directories remained, so the combined check failed. After confirming the original release source and browser module hash, the isolated cleanup removed both and confirmed zero remained. This run predates background recovery.

[Run 429](workspace-examples/harlowe-continuous/windows-recovery.txt) exercised the revised transport and real directory permissions in an isolated, unoptimized Cargo harness on Windows x64. All four tests passed. The delayed-lock test kept the parent pinned through an unsuccessful rename, permitted independent cleanup and preserved the unrelated file. Chrome captured Bracken Pier and Lantern Gate at 800 × 640. Both ordinary profiles disappeared immediately. A separate Bracken Pier session held a fixture file open past the immediate budget. Deletion initially failed as expected, then succeeded after release at 5.174 seconds from initiating close. No test profiles remained.

An earlier manually linked harness timed out at the first browser command. A separate diagnostic reproduced malformed JSON serialization with those manually linked artifacts. The Cargo-built QT control passed an inline-image playtest and the independently Cargo-built harness passed the four tests above. Discard the manual link as a browser comparison. The optimized comparison below keeps the immediate deletion requirement open. The published MSI and ZIP are unchanged.


### Optimized Windows recovery comparison

[Run 430](workspace-examples/harlowe-continuous/windows-navigation.txt) used the optimized MSVC test executable `ac910eeb67c4` on dell in Session 0. The source was the cd0b24e9636f Windows release with only the three listed player files replaced. The optimized app and CLI build took 17 minutes. The linker warned about missing debug information for a C runtime object (LNK4099). The pin and immediate retry control passed in 0.18 s. A separate deliberately held file produced the expected sharing error, remained protected and was removed after release. That control passed in 5.05 s.

| Run | Named player tests | Seconds | Immediate cleanup failures | Profiles remaining |
| --- | --- | ---: | ---: | ---: |
| Compiling, first | 9/9 | 278.99 | 9 | 0 |
| Compiling, second | 9/9 | 80.61 | 0 | 0 |
| After build | 9/9 | 79.18 | 0 | 0 |

All 54 job observations showed zero active browser processes. Nine first-run profiles each had between one and eight locked files at the four-second limit. The probes showed no directory conflicts. No background recovery reported expiry or unavailability. The isolated profile area was empty at all three exits without operator removal. The prior release source was restored and its browser file hash matched. The MSI and ZIP on the share were unchanged.

**Qualification remains open.** The first run failed the immediate cleanup rule. Its 119 compiler samples also included intervals of 9.411, 21.379 and 6.313 seconds, beyond the six-second limit. The second had 40 samples and a maximum interval of 2.055 seconds. `sdk/check-private-player.py --windows-load DIR` rejected the real set. The checker now requires both named controls and allows the expected sharing error only in the deliberate lock control. A positive synthetic set passed and 20 negative sets failed. The run demonstrates eventual cleanup during a live process. It cannot guarantee cleanup after forced process termination or qualify interactive installed playback.

### Serial Windows release comparison

Run 441 on dell used the same release archive, three player files and optimized test executable as 430. The offline MSVC command was `cargo build --jobs 1 --frozen --release --target x86_64-pc-windows-msvc -p qt-app -p qt-cli`. It finished in 90 min 41 s with LNK4099, about 5.3 times the earlier 17-minute build. The pin control passed in 0.19 s and the intentional lock control passed in 5.05 s.

| Suite | Named tests | Elapsed seconds | Samples with rustc | Longest gap (s) | Positive CPU increments (s) |
| --- | --- | ---: | ---: | ---: | ---: |
| Compiling, first | 9/9 | 80.617 | 77/80 | 1.029 | 57.422 |
| Compiling, second | 9/9 | 80.381 | 79/79 | 1.037 | 77.078 |
| After build | 9/9 | 81.359 | — | — | — |

The [compiler samples](workspace-examples/harlowe-continuous/windows-serial/load.csv) contain actual elapsed times. CPU increments count consecutive positive-count observations without interpolation. The 54 browser jobs drained with zero active processes, no immediate cleanup failures and [zero remaining profiles](workspace-examples/harlowe-continuous/windows-serial/profiles.log). Both the original receipts and the portable set passed `python3 sdk/check-private-player.py --windows-load docs/workspace-examples/harlowe-continuous/windows-serial`. The portable set normalizes line endings and retains only the final Cargo summary in build.log.

The restored staged browser source matched `c7091e195695`. The comparison built qt.exe (`c1530cda6610`) and qt-cli.exe (`c12873b1bc9c`). The shared MSI and ZIP are unchanged. This is a Session 0 comparison using a pinned test binary. Unrestricted parallel load, installed interactive playback and qualification of later desktop changes remain open. A single successful serial run does not establish the cause of the prior failure.


### Apple silicon headless playback

The [native Mac run](novelist-sugarcube-roundtrip.md#native-apple-silicon-playback) passed Bracken Pier, Glass Observatory, the text prompt and keyboard, direct reveal and pointer input, expression lookup, and both SugarCube cases. This exercises the production browser module in the qt-app test executable. The interactive packaged Mac journey remains open.

### Optimized Linux keyboard and player checks

After the desktop keyboard routing change, build `401b9f0dd9bb` and CLI `ebe644a4c739` passed seven isolated desktop runs on X11. [Measurements and build hashes](workspace-examples/harlowe-continuous/keyboard-routing/results.json) include both SugarCube checks and the Harlowe observations. The [Bracken Pier sign](workspace-examples/harlowe-continuous/keyboard-routing/revealed-sign.png) appeared after a click in Live and on-demand playback. Signal again advanced the counter and revoking the package stopped the player. Escape also cancelled a held pointer and the reopened story accepted input.

All 18 down, move and release sequences arrived in order with one held move each. Across three repetitions each of 70, 300 and 1,200 ms, the largest absolute midpoint and release interval errors against XSync were 13.14 and 22.47 ms in Live, and 21.73 and 25.74 ms with Continuous enabled. Three-second samples showed 12 changes in Live, 23 in Continuous, 22 after resume and 22 after refocus. Both 1.5-second paused and unfocused intervals showed zero changes. These samples measure a visible marker in a private virtual window. They cannot establish physical presentation timing or a latency bound.

Run `sdk/check-harlowe-live.py QT CLI OUT --live` with one fresh output directory per option set. The runs used `--reveal`, `--continuous`, `--hold --drag --timing`, `--hold --drag --timing --continuous` and `--hold --cancel`. The environment had no inherited DISPLAY or WAYLAND_DISPLAY and used `OMP_THREAD_LIMIT=1`.

### Parallel Windows player comparison

On dell, run 461 used the optimized x64 MSVC player tests `f566af52c568` from tree `2812c6fff92c` in Session 0 while compiling the desktop tests for `13d0adc33511`. The two snapshots have identical player code. The new build used Cargo’s default parallelism and a separate source and target directory. It completed in 14 min 01 s with LNK4099 for unavailable MSVC debug symbols. This load was an optimized test build, whereas run 441 compiled the two application binaries serially.

| Run | Cases | Elapsed (s) | Samples with rustc | Maximum gap (s) | Observed CPU increments (s) | Retry messages |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Loaded 1 | 9/9 | 83.53 | 83/83 | 1.032 | 91.25 | 5 |
| Loaded 2 | 9/9 | 96.24 | 95/95 | 1.027 | 342.83 | 12 |
| Post-build | 9/9 | 80.63 | — | — | — | 0 |

The [compiler samples](workspace-examples/harlowe-continuous/windows-parallel/load.csv) and [profile counts](workspace-examples/harlowe-continuous/windows-parallel/profiles.log) passed `python3 sdk/check-private-player.py --windows-load docs/workspace-examples/harlowe-continuous/windows-parallel`. Both named controls passed. Only the deliberate locked-file control reported the expected sharing failure. Across the three story runs all 54 browser jobs reached zero active processes, all immediate removals met the four-second limit, and no profiles remained. The portable receipts normalize line endings. One successful parallel comparison does not identify the cause of run 430 or cover forced termination, physical input or installed desktop playback.

### Direct text entry in the dock

Owner497 verified the packaged Linux x86-64 Write player in two private Xvfb sessions with Chrome 159.0.8154.112. Under **Interact directly → Text and keys**, click a field inside the story, stage text and choose **Insert text**. Ordinary typing and clipboard contents are never forwarded automatically by this control.

The previous package [staged Northx](workspace-examples/harlowe-direct-text/before.png) and [lost it](workspace-examples/harlowe-direct-text/lost.png) with no field focused. The updated player [keeps the text and asks for a field](workspace-examples/harlowe-direct-text/no-field.png). The test scrolled down twice, focused a real input, and deliberately cancelled the first browser edit using beforeinput. The [refused edit](workspace-examples/harlowe-direct-text/blocked.png) kept the draft. On [successful retry](workspace-examples/harlowe-direct-text/accepted.png) the player cleared the staging box. Backspace and Enter produced [Beacon confirmed](workspace-examples/harlowe-direct-text/confirmed.png) only for the exact value North. [Standard controls](workspace-examples/harlowe-direct-text/returned.png) showed North and [revocation](workspace-examples/harlowe-direct-text/revoked.png) stopped play. Both live and on-demand checks compared the original Twee bytes and checked that no novel.json appeared.

The private browser reports a one-shot trusted input event on the focused field. Only its UTF-16 length is returned for confirmation. A missing or short event leaves the draft available and asks the writer to inspect the field before retrying. Story scripts can still transform the value after insertion. This check covers explicit input in the direct viewport. It does not qualify arbitrary custom widgets or other operating systems.

[Build hashes and results](workspace-examples/harlowe-direct-text/checks.txt) cover the locked release build with LTO off and 16 codegen units. The extracted Debian binaries matched the build outputs. To reproduce with those binaries, set BIN to the extracted usr/bin directory and OUT to a fresh output directory.

```sh
for mode in --live --no-live; do
  for check in --keyboard --wheel; do
    env -u DISPLAY -u WAYLAND_DISPLAY OMP_THREAD_LIMIT=1 python3 sdk/check-harlowe-live.py \
      "$BIN/qt" "$BIN/qt-cli" "$OUT/$mode-$check" "$mode" "$check"
  done
done
```

All nine private Chromium player tests passed separately, including Unicode contenteditable insertion, cancelled input, the Harlowe and SugarCube traces and native prompts. Formatting and strict workspace Clippy passed. The workspace suite passed 1,820 tests with 45 ignored.

### Sustained playback in Write

Owner498 ran the extracted Linux package `4f4eae105d37` on a private 60 Hz Xvfb display. The [central player](workspace-examples/harlowe-sustained/sustained.png) rendered an animated marker inside the story. The check read the actual window pixel 10,626 times during 180 seconds without input. It observed 2,179 colour changes, or 12.11 per second. Each ten-second interval had 119–124 changes. The p95 gap between changes was 101.40 ms and the maximum was 105.14 ms. The maximum gap between probe reads was 19.61 ms. See [intervals](workspace-examples/harlowe-sustained/sustained.json) and [raw observations](workspace-examples/harlowe-sustained/continuous-samples.json.gz).

Live view showed 12 changes in three seconds. Continuous showed 36, then zero during a 1.5 second pause and 37 after resuming. Removing window focus stopped visible changes for the 1.5 second sample. Restoring focus produced 36 changes in three seconds. Take the lantern reached Signal Gate and [Signal again](workspace-examples/harlowe-sustained/after-signal.png) advanced the state to one. [Revoking the grant](workspace-examples/harlowe-sustained/revoked.png) stopped play. The source stayed byte-identical and no novel.json appeared.

Reproduce with `env -u DISPLAY -u WAYLAND_DISPLAY OMP_THREAD_LIMIT=1 python3 sdk/check-harlowe-live.py "$QT" "$CLI" target/sustained --live --continuous --sustained` and a fresh output directory. This measures distinct sampled colours in one Linux fixture. The 20 Hz ceiling applies to capture requests. Neither browser frame delivery nor physical screen timing follows from that ceiling. Other platforms, physical input and longer or more demanding stories remain unqualified.

### Windows verification after direct text entry

On dell the frozen x64 MSVC private player test command returned [exit 0](workspace-examples/windows-station/checks.txt) with executable `1820ffca3603`. After SSH recovered, `sdk/check-private-player.py --player-log` verified all nine tests by name. They passed in 79.83 seconds, including Unicode insertion, refusal and retry, native prompts, Harlowe and SugarCube traces, image playback and browser controls. The Windows package checks ran on a noninteractive station. They do not verify display of the story, keyboard or mouse interaction in a visible Write window, or physical timing.

### Forced Windows host exit

On dell in Session 0, the release-profile QT test host loaded Bracken Pier through the real Harlowe player, took the lantern, saved a slot at Signal Gate and read back a private local storage marker. An independent test process attached an observation job before allowing the host to launch Chrome. It terminated only its own child host, without holding QT’s browser job handle. The observation job had no kill-on-close policy. A fresh player started at Quay with neither the load link nor the marker.

[Four runs on the Windows MSVC test executable](workspace-examples/windows-relocation/native.txt) each went from nine active processes including the host to zero. Observed times were 6.9159, 7.7835, 7.4823 and 8.1515 ms. The three direct repeats used the same hash before and after execution. These times describe this machine and run only.

**Before the independent owner.** Each run found one private root after the host died. The independent test fixture removed its own directory after recording this observation. A production crash has no such fixture. This verifies process termination and new-session isolation, without establishing on-disk erasure or the contents of the residue. Recovery must protect the original directory identity and avoid general searches of the temporary directory. Physical and installed desktop playback remain unverified.

Reproduce on Windows in a disposable session with Chrome installed. The supervisor runs in its own test process and needs permission to assign its spawned child to a private Windows job.

```powershell
cargo test --frozen --release --target x86_64-pc-windows-msvc -p qt-app --bin qt -- --ignored --exact manuscript::sugarcube::forced_exit::abrupt_host_exit --nocapture --test-threads=1
```

### Windows private profile owner

The Windows desktop starts one hidden copy of its own executable before creating the browser job. The owner creates a random temporary root and holds a Windows directory handle without delete sharing. It applies the current user's protected ACL to the new `player` directory. The only path information on the protocol is the new leaf name sent **from** the owner. No cleanup command selects a path. Chrome sees the private directory and inherits only its browser transport handles.

The desktop retains the write end of the owner's control pipe. A normal close releases the browser job first and requests cleanup. A forced exit closes the pipe independently of Rust destructors. The owner waits briefly for the browser job to drain, then removes the player subtree while it still holds the pin. After releasing the pin it can remove only an empty root. There is no scan of the user's temporary directory and no attempt to import or recover a crashed player's saves.

The immediate retry budget is four seconds. Selected access, sharing, lock and pending-deletion errors can trigger up to 15 minutes of additional retries, with a maximum 15-second interval. A desktop can grant eight concurrent extended retries during normal shutdown. Pipe loss triggers recovery directly. Exhausting the normal grant limit, persistent filesystem errors, terminating the owner as well as the host or shutting down the machine can still leave files. An eventual deletion does not count as passing the immediate cleanup deadline.

The forced-exit regression observes the entire child job and checks the exact original root, including the case where it is empty. The independent release executable check exercises malformed input, explicit close, end of input, and an exclusive file lock held past the immediate retry budget. Both checks retain a lookalike sibling and verify its contents. Run the latter in an isolated Windows Session 0 with a previously recorded release hash.

```powershell
./sdk/check-story-profile.ps1 -Executable $qtExe -Sha256 $expectedHash
```

[Owner502 forced exits on dell](workspace-examples/windows-profile-owner/forced-exit.txt) used 815 verified inputs and the optimized MSVC test binary. Each of four runs counted ten processes including the independent owner and reached zero in 433.5–437.4 ms. All four observed zero roots **before** fixture cleanup, an intact sibling and a fresh player without the previous slot or marker. These times include directory cleanup and are not browser shutdown latency. The previous nine-process measurement ended without deleting the profile.

The helper's test harness reported Windows error 232 when printing its final test status to the deliberately killed host. The observer independently verified cleanup and the next player's storage. The controlled delayed-lock case separately reported one file lock and error 32 at the immediate deadline, then succeeded after release. Both pinning tests and all four selected Focus editing runs passed. A standalone Windows GUI probe passed the four pipe controls. The release-profile linker reported missing CRT debug information (LNK4099).

The [nine Windows player cases](workspace-examples/windows-profile-owner/player-tests.log) passed separately. After SSH recovered, the local validator confirmed each test by name. All 18 browser jobs drained. Four transient sharing retries completed within the immediate deadline. Earlier packaged results apply to the previously distributed build.

### Windows profile owner under load

The [optimized GUI executable](workspace-examples/windows-profile-owner/release.txt) built in 16 min 15 s on dell, using the frozen inputs above. The retrieved 146,603,008-byte file matched the remote SHA-256. Its real entry point passed malformed input, requested close, pipe loss and a file held exclusively for 4.8 seconds after pipe loss. Every case left zero roots and an unchanged sibling. This tests the executable in Session 0. It does not exercise an installed shortcut or interactive desktop. The previously distributed packages are unchanged.

| Same optimized test binary | Passed | Drained jobs observed | Roots at exit |
| --- | ---: | ---: | ---: |
| [First run during compilation](workspace-examples/windows-profile-owner/load/loaded-1.log) | 9/9 | 18 | 0 |
| [Second run during compilation](workspace-examples/windows-profile-owner/load/loaded-2.log) | 7/9 | 14 | 2 |
| [After compilation](workspace-examples/windows-profile-owner/load/idle.log) | 9/9 | 18 | 0 |

The [second run's diagnostics](workspace-examples/windows-profile-owner/load/loaded-2.err) report Windows sharing violations on 16, one and seven files at the four-second limit. Both trace tests failed their profile-removal assertions. The early failures prevented a full set of job observations. The two [remaining roots](workspace-examples/windows-profile-owner/load/profiles.log) disappeared without operator action before the idle control. A check of the isolated directory while rustc was still active returned zero. The exact deletion times and the process holding the files are unknown.

The [compiler samples](workspace-examples/windows-profile-owner/load/load.csv) cover 133 and 108 observations with maximum gaps under 1.1 seconds. The [run times](workspace-examples/windows-profile-owner/load/results.txt) were 135.14, 110.31 and 103.79 seconds. The strict command below correctly fails on the remaining roots. Keep the immediate cleanup requirement open. Deferred removal after host exit and immediate cleanup under load are separate outcomes.

```sh
python3 sdk/check-private-player.py --windows-load docs/workspace-examples/windows-profile-owner/load
```

### Linux profile storage under quota

The original player failed 9/9 headless checks while waiting for browser replies. A private Bracken Pier probe with Chromium diagnostics enabled showed repeated cache writes failing with quota error 122, GPU subprocess exits and browser termination. The filesystem still reported over 6 GiB free. The same probe captured ten frames successfully after moving only the disposable home to the private session filesystem.

On Linux the player now tries `/run/user/<effective uid>` first. It checks the directory itself without following a final symlink, requires the effective owner's UID and mode 0700, and creates a new mode-0700 child for each browser. It passes only the child as the browser's home, working directory and temporary directory. It ignores caller-supplied profile locations. If the directory is absent, fails these checks or cannot create the child, the existing absolute `/tmp` fallback applies. A quota exhausted in both locations can still prevent playback. This does not remove other sessions' files or change the macOS path.

[Owner503 Linux player tests](workspace-examples/linux-profile-quota/player-tests.log) passed 9/9 with the caller's TMPDIR unset. All [five geometry cases](workspace-examples/linux-profile-quota/geometry-tests.log) passed. The suite includes both story formats. The new ownership test rejects a symlink, mismatched UID and mode 0750, then checks child privacy and cleanup. Formatting and strict Clippy passed. With scratch fixtures under this repository's ignored target directory, one CLI prompt-discovery test did not find its template. With a fresh external scratch directory under /var/tmp, the unchanged workspace passed 1,828 tests with 45 ignored. No CLI code was changed.

```sh
python3 sdk/check-private-player.py --logs docs/workspace-examples/linux-profile-quota
```

### Windows lock attribution

The [test-only diagnostic](../crates/qt-app/src/story_profile/diagnostics.rs) runs after the four-second cleanup deadline. Set `QT_STORY_LOCK_REPORT=1` on the Windows test process to pass that single opt-in to its private owner. The shipping executable has no attribution query. The standard cleanup test keeps the flag unset so that its expected diagnostic remains unchanged.

The original probe checks up to 2,048 entries under the owner's pinned player directory. It skips reparse points and requests delete access without deleting files. For at most 64 files denied with a sharing violation, the diagnostic asks Windows Restart Manager which applications are associated with those resources. It reports counts for cache paths and database-like extensions, with aggregate application counts for the querying process, known browser labels, services and other applications. It never sends a shutdown or restart request, logs file paths or retrieves command lines.

An empty result cannot exclude an external lock. A file can be released between the two checks, and the API can miss locks. An API error, including an oversized process list, is reported separately. A positive match identifies an application associated with a resource at query time. It cannot prove which handle prevented deletion during the earlier retry interval.

[Owner504 native controls](workspace-examples/windows-profile-owner/attribution/controls.txt) passed five named checks with 816 verified inputs on dell. The exclusive-file control identified the harness, then confirmed the same process was absent after release. The forced-exit case drained all ten observed processes in 415.5 ms and left zero private roots. After completing cleanup the private helper test exits directly, avoiding a second attempt by the test harness to write its summary to the terminated host. The release linker still reports LNK4099 for missing CRT symbols.

Owner504 repeated both players during an optimized desktop build on dell in Windows Session 0. The first setup stopped before the comparison. The retry used separate output streams and a new scratch directory. The [first suite](workspace-examples/windows-profile-owner/attribution/load/loaded-1.log) passed 9/9 in 122.38 seconds with 18 drained jobs. The [second](workspace-examples/windows-profile-owner/attribution/load/loaded-2.log) passed 7/9 in 149.54 seconds. Both Harlowe and SugarCube failed the immediate removal assertion. All 14 observed jobs in that run reported zero active processes. One private directory remained at process exit and a later check found none while the compiler was still running. No manual removal took place. Its exact lifetime is unknown.

The [four delayed samples](workspace-examples/windows-profile-owner/attribution/load/loaded-2.err) covered 2, 3, 2 and 7 files. Windows reported 1, 2, 1 and 2 Chrome or Chromium associations respectively and zero other application classes. A [separate deliberate lock](workspace-examples/windows-profile-owner/attribution/load/cross-process.txt) correctly reported one other process and no browser. These results leave open whether the associated processes belonged to the private job and when they released the resources. The next measurement should correlate job membership and process exit with the observed associations without retaining process identities in logs.

The [compiler samples](workspace-examples/windows-profile-owner/attribution/load/load.csv) recorded active rustc processes at all 121 and 133 observations, with 336.81 and 831.83 CPU seconds of growth. The second run also had a 9.96-second interval between observations, exceeding the six-second limit. Keep the strict four-second removal threshold and the sampling requirement. The following comparison is expected to fail on the recorded nonzero directory count.

```sh
python3 sdk/check-private-player.py --windows-load docs/workspace-examples/windows-profile-owner/attribution/load
```

After compilation, the [idle run](workspace-examples/windows-profile-owner/attribution/load/idle.log) passed all nine named cases in 101.22 seconds with 18 drained jobs and no remaining directory. The [release build](workspace-examples/windows-profile-owner/attribution/load/build.log) finished in 13m 54s with LNK4099. The desktop executable SHA-256 was `2DF9A89CDC3956C454579AEE31C00C5419C8625B70969179698EFFE578ADD388`. The comparison wrapper exited nonzero. The individual logs and [counts](workspace-examples/windows-profile-owner/attribution/load/profiles.log) are retained independently. The tests used the matching [test executable](workspace-examples/windows-profile-owner/attribution/load/test-hash.txt), not an interactive installed session.

### Windows process exit checks

QT snapshots up to 64 members of the private browser job before sending Browser.close and checks the job again before terminating remaining members. For every newly observed process it opens a non-inheritable synchronization and limited query handle. It retains the handle only after verifying membership against the same private job with [IsProcessInJob](https://learn.microsoft.com/en-us/windows/win32/api/jobapi/nf-jobapi-isprocessinjob). Shutdown continues to use the private job for termination. No process discovered by identifier is sent a termination signal. The snapshot remains local to this player.

After job accounting reaches zero, QT waits on the captured handles with the time remaining in the same two-second job deadline. This leaves the four-second deletion deadline and slower recovery path intact. Test builds report only aggregate counts, including how many processes were still unsignalled at the first sample and how many had not signalled at the end. A failed enumeration or unavailable handle counts as a miss. Job totals also include already exited processes that may never appear in either snapshot. A drained snapshot cannot identify a particular file handle or establish that all possible resource users have exited.

For new Windows comparison receipts use `python3 sdk/check-private-player.py --windows-exits --windows-load DIRECTORY`. This adds the private live-process control to the nine player cases, requires 19 paired job and process observations per run, and rejects missed or unfinished checks. The original command remains available for historical nine-case comparisons.

Owner506 [native Windows controls](workspace-examples/windows-profile-owner/exits/controls.txt) passed 6/6 on dell. In the live membership test the current test host was excluded. The job reported zero active processes while its one captured browser handle was still unsignalled. The wait finished after 6 ms with no pending handle. The forced host exit separately drained ten processes in 437.36 ms with zero private directories before fixture cleanup. This demonstrates a gap between job accounting and process exit. It does not attribute the older sharing failures to that gap.

**Loaded player results.** The first ten-test suite passed all named assertions, with 19 drained jobs and 147 observed handles. Eight were initially unsignalled and all finished within the budget. No directory remained. The second passed eight tests. Both Harlowe and SugarCube failed the immediate removal assertion. All 15 observed jobs reported zero active processes, with zero snapshot misses and 115 handles observed. The three slow shutdowns reported the following results.

| Processes observed | Initially unsignalled | Still unsignalled at their waits | Elapsed wait (ms) | Files denied delete access | Browser associations |
| ---: | ---: | ---: | ---: | ---: | ---: |
| 8 | 8 | 6 | 2012 | 16 | 2 |
| 9 | 9 | 6 | 2003 | 7 | 1 |
| 8 | 8 | 5 | 2011 | 3 | 2 |

Wait durations include scheduling overhead. The file samples followed the failed waits. They identify application classes, without mapping files to individual processes. Two private directories remained at the second test process exit. A later check of the same private scratch directory found zero before the build ended. Both sampling series showed compiler activity, with maximum gaps below 0.75 seconds. The private job accounting gap is confirmed, and waiting two seconds for verified members did not prevent the late removals. Keep the original deadlines and the release gate open. The next investigation should distinguish a blocked graceful browser close from slow forced termination under compilation.

**Receipt handling.** The old Windows PowerShell comparison wrapper also recorded failure when a redirected process returned a passing test summary without an available ExitCode. Running the same test executable with a single test listing reproduced an empty status without retaining the handle and zero with it retained. Preserve the original comparison results. Treat its libtest summaries, process observations and directory counts as separate evidence.

[The single-run collector](../sdk/run-private-player.ps1) requires a fresh output directory and a known test executable digest in Windows Session 0. It starts the process directly, drains both streams independently, saves the actual exit code and counts only its own temporary roots at process exit. Use `-CompilerId` with the designated production rustc process and `-Run 1` or `-Run 2` for a loaded run. Without those arguments the caller must first verify the compiler is idle. `python3 sdk/check-private-player.py --windows-run DIRECTORY` checks one run only. `--player-log` checks named assertions and cannot qualify cleanup.

**Owner506 verification on dell.** The optimized x64 executable built in 15m 19s with LNK4099. [All four executable controls](workspace-examples/windows-profile-owner/exits/runner.txt) passed. The [initial post-build suite](workspace-examples/windows-profile-owner/exits/load/idle.log) passed 10/10 with 19 drained jobs and 146 observed handles. The old [wrapper flags](workspace-examples/windows-profile-owner/exits/load/results.txt) remain preserved, including the status discrepancy for that run and [the first loaded suite](workspace-examples/windows-profile-owner/exits/load/loaded-1.log). The [second loaded trace](workspace-examples/windows-profile-owner/exits/load/loaded-2.err) and [directory counts](workspace-examples/windows-profile-owner/exits/load/profiles.log) fail the comparison independently of the wrapper issue.

A scratch copy of the collector with only the libtest argument changed to an [intentionally invalid option](workspace-examples/windows-profile-owner/exits/bad-input/idle.err) preserved [exit 101](workspace-examples/windows-profile-owner/exits/bad-input/results.txt). The unmodified collector ran against the same test executable after compilation, captured [exit zero](workspace-examples/windows-profile-owner/exits/direct/results.txt) and passed all 10 named cases with 19 paired job and exit observations and no remaining directory. This confirms the idle collection path. The new collector's compiler sampling path still needs a separate loaded run.

```sh
python3 sdk/check-private-player.py --windows-run docs/workspace-examples/windows-profile-owner/exits/direct
# Expected to reject the nonzero exit and the second loaded run respectively
python3 sdk/check-private-player.py --windows-run docs/workspace-examples/windows-profile-owner/exits/bad-input
python3 sdk/check-private-player.py --windows-exits --windows-load docs/workspace-examples/windows-profile-owner/exits/load
```

### Windows graceful shutdown

The Windows player now queues a browser-level close on its bounded writer and keeps reading pending output during the existing one-second grace period. It discards those bytes without dispatching further story events. If the queue is already full, the owner proceeds to job teardown. The two-second job and process deadline and private profile retry policy are unchanged. Diagnostics in test builds distinguish a queued command, a completed write, the browser leader's exit and descendant process signals.

Owner508 passed [seven native controls](workspace-examples/windows-profile-owner/graceful/controls.txt) on dell in Session 0. The full pipe delivered 1 MiB and the non-reading peer did not block shutdown. A real Chrome control drained 286 bytes and exited in 82 ms. The separate held-file recovery test deliberately reports a sharing violation before releasing its lock.

The [first player run](workspace-examples/windows-profile-owner/graceful/loaded-1/loaded-1.log) passed 10/10 with exit 0. All 18 browser leaders exited within 203 ms. The 19 jobs had no remaining observed processes and left zero private directories. **This was not a sustained-load pass.** The [compiler samples](workspace-examples/windows-profile-owner/graceful/loaded-1/load.csv) cover only the first 25 seconds of 109. The [production compiler](workspace-examples/windows-profile-owner/graceful/build-error.txt) could not see Checklist in the reused library, although the verified source contained that variant. The private test harness preserved older file dates when copying between builds. The regular Windows release script already refreshes source timestamps. The retry uses a separate input tree and refreshes timestamps for the affected crates before each target. The incomplete trial is kept separate from the retry.
