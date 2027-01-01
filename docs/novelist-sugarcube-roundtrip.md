# SugarCube 2 round-trip plan for Novelist

The first compatibility target is **SugarCube 2.37.3 in Twine 2.12.1**. Record the actual editor and runtime versions in the verification run. Support a small stateful story end to end before expanding the macro set. Keep existing static Twee import/export and Qt's offline reader available. Twine's Twee importer uses the story's declared format and version, or its default format when those fields are absent. [Twine import reference](https://twinery.org/reference/en/story-library/creating.html) · [Twine 2.12.1 release](https://github.com/klembot/twinejs/releases/tag/2.12.1) · [SugarCube releases](https://www.motoslave.net/sugarcube/2/releases.php)

The current baseline passed all three `twee`-filtered publication tests. They check static round-trip fidelity, warnings for untranslated SugarCube macros and rejection of guarded export. Use the stateful fixture below for the new compatibility gate. [Baseline tests](../crates/qt-novel/tests/publication_boundary.rs)

## N9a · Preserve Twine source and establish the reference trace

- Start with the original [Lantern Gate fixture](../crates/qt-novel/tests/fixtures/sugarcube-roundtrip.twee). Import it into stock Twine, play both routes and publish HTML. Record the start, offered choices, rendered passages, state changes and endings. Capture Back, restart and a save/resume case. Use a fresh test story library and browser profile.
- Extend the existing inert import to retain the incoming IFID, story format and version, start, title, passage names, tags, position and size, tag colors, zoom, original passage bodies and special passages. Preserve unknown metadata and source spans for diagnostics. Import both Twee and Twine-published HTML. Map Twine passage names to stable Novelist scene IDs while preserving inline choice placement and separate choices that share a destination.
- Keep format-native source as the authority for imported passages and derive the typed Novelist projection from supported expressions. Structured edits update that source and regenerate the projection. Preserve unsupported constructs as inert source. Flag which passages and choices are affected and hold the compatibility build when a guard or effect remains unresolved. Existing static import behavior stays available as an explicitly selected conversion. [Twee 3 specification](https://github.com/iftechfoundation/twine-specs/blob/master/twee-3-specification.md) · [Current Qt importer](../crates/qt-novel/src/twine.rs)

## N9b · Verify the first stateful round trip

- Support the fixture's subset using a typed parser and the existing route evaluator. Cover `StoryInit`, Boolean and integer story variables, assignments, bounded addition, comparisons and conjunction, conditional prose, `print`, and static or macro links with click-time setters. Reuse N8 state and history where their semantics match the reference. Keep novel-specific canon and private memory separate from player variables. [SugarCube macros and state](https://www.motoslave.net/sugarcube/2/docs/) · [Qt choice rules](../crates/qt-novel/src/structure/rules.rs)
- Export editable Twee with the original IFID and explicit SugarCube format/version. Preserve unedited source, inline links, metadata and special passages. For edited supported expressions, emit valid SugarCube syntax. Build to a new destination and show passage-level diagnostics for unsupported or ambiguous behavior before writing. [Current static exporter](../crates/qt-novel/src/package/twee.rs)
- Run the **real Twine gate** below from the Novelist package UI. Pair the recorded Twine check with an automated state and rendered-output comparison using the pinned stock runtime. A Qt-to-Qt import/export test covers structural regressions. The Twine gate supplies the external compatibility evidence. Keep N9b open until both pass.

### Real Twine gate

1. Import the original fixture into Twine. Confirm the non-first starting passage, IFID, SugarCube version and passage map metadata. Publish to a new HTML file, then import the Twee and published HTML into separate Novelist test projects. Verify that both yield the same supported graph and state.
2. In Novelist, update the Gate prose with a non-ASCII edit and change the Unlock threshold from two coins to three through the supported editor. Export to a new Twee file. Import it into a clean Twine library, confirm the retained format and identity, and publish and play it in Twine. Export Twee from Twine and import that result into a fresh Novelist project. Repeat the metadata and behavior checks on the returned copy.
3. Capture a trace at each visit with passage, rendered prose, offered choices, Boolean and counter values, and ending status. Compare the original Twine trace with original Novelist behavior and compare both edited traces with the expected changes. Use the same paths in both tools.

| Path or operation | Expected trace |
|---|---|
| Start → Search the wreck | Quay starts with key false and zero coins. Search reaches Gate with key true and one coin and shows the key prose. |
| Search → Circle the harbour | The loop returns to Gate and adds one coin per visit. The original story offers Unlock at two coins. The edited story offers it at three. |
| Walk past → Circle to the same counter value | Gate shows the rope prose, and Unlock stays hidden even with enough coins. Both arrivals keep their distinct history. |
| Unlock and Leave | Unlock consumes the key and reaches Open. Leave reaches Closed. Both endings display the expected prose. |
| Back, restart and save/resume | Compare the restored state, rendered passage and offered choices using each engine's own history and save mechanism. Use the observed stock SugarCube trace as the reference for history semantics. |

Confirm equivalent state and output after the return import, including the intentional prose and threshold edits. Seed private notebook, Writer Style, ledger and route-review markers in the Novelist test project and check that they stay outside exported source and HTML. Record the fixture revision, tool versions, trace comparison and pass/fail. Report any skipped Twine run explicitly. [Twine playtest reference](https://twinery.org/reference/en/publishing/testing.html) · [Twine publishing and Twee export](https://twinery.org/reference/en/story-library/exporting.html)

## N9c · Passage authoring and reimport into an existing story

Add a passage map with create, rename, connect, start selection, tags and source navigation. Update links on rename and expose inline source and typed state controls. Use the last imported/exported source revision as the common base for a reimport preview. Apply unambiguous external changes and present concurrent edits for author review. Keep open drafts and scene identities intact. Verify moves, renames, same-target choices, source edits on both sides and an interrupted import. Support archive and multi-file import as separate operations with explicit story/source selection.

### Restart and export continuity acceptance

- Preserve the last imported base independently of the last exported Twee. After export, let the author explicitly compare a returned revision against the exported text. Check that a later local edit and a returned change to the same passage yield a three-way review against the exported value. Retain the original file set when the author continues with it.
- Follow the [desktop draft recovery pattern](../crates/qt-core/src/documents.rs) with a separate project-private record and writer lease. Bind reads and writes to the active Novelist grant. Keep ordered relative paths, the selected archive IFID, source revisions, confirmed passage identities, structural replay data, local text and selection. Exclude player sessions, unconfirmed matches, pending state controls and unreviewed merge choices. Never embed recovery data in a story.
- Recover a dirty draft after process termination during comparison. Leave incoming files alone. Changed or missing inputs need a visible recovery choice. Prevent a stale writer from replacing a more recent checkpoint. Exercise invalid records, revoked access, path replacement, independent projects, clean close and explicit discard. Reopen a multi-file story and a selected archive member on the isolated desktop.

## N9d · Target-format preview, debug and publish

Add an explicit SugarCube playtest and playable HTML export using a pinned compatible compiler or Twine build flow. Verify the runtime emitted in the HTML. Reuse the browser parity harness where useful. Offer play from the start, replay to an arrival, or test from a passage with a disposable state. Inspect variables, effects and hidden choices at each visit. Keep target runtime code and any imported scripts isolated from the host editor, credentials and project services. Preserve stylesheet and asset references and validate packaging in the published result. [Existing offline parity harness](../crates/qt-novel/tests/support/offline.rs) · [Compiler format selection](https://www.motoslave.net/tweego/docs/)

## N9e · Expand compatibility by verified feature

Publish a versioned support matrix for import, structured editing, native preview and target-format playback. Add collections and inventory, additional conditionals and variants, passage includes, initialization hooks and supported media behavior in tested slices. Retain source for features handled by the stock runtime and show the author when native preview is partial. Add another format only with its own fixtures and end-to-end trace. Keep reader disclosure and author-memory boundaries intact as the supported state model grows.

## Stock reference run

The [browser check](../sdk/check-sugarcube.cjs) imported the original fixture into a fresh library, used **Build → Publish to File**, **Export As Twee** and **Play**, then opened the published file in an independent Chrome context. Both runs reported SugarCube 2.37.3+10338. The published story identifies Twine 2.12.1, start PID 3 (Quay), the fixture IFID, zoom 0.8 and blue merge tags. The harness checks all five passage positions and sizes. See the [Twine map](workspace-examples/twine-lantern.png), [returned source](../crates/qt-novel/tests/fixtures/sugarcube-returned.twee), [published story data](../crates/qt-novel/tests/fixtures/sugarcube-storydata.html) and [original trace](../crates/qt-novel/tests/fixtures/sugarcube-original.json). Two independent runs produced identical trace files.

At the first Gate visit after Search the wreck, the player held the key and one coin. Circle the harbour offered Unlock at two. Unlock consumed the key. Back restored both coins and the key. Loading the browser slot after Leave restored the same choices, prose and variables. Restart cleared both variables. The Walk past route never offered Unlock, including at two coins.

### Source fidelity rerun

After adding passage spans, unpacked the SHA-256-verified Twine 2.12.1 web
archive and imported the original fixture in a fresh Chrome profile. The
12 visits from Twine Play and the separate published file agreed. The
trace and returned Twee matched both checked-in references byte for byte.
QT parsed that new full publication and replayed the reference. Native
tests also check quoted `>` in headers, tag-like strings in script and
comment wrappers, mixed case, Unicode, a passage-initial BOM, empty bodies,
line endings and encoded entities. Unescaped comments, doctypes and
ambiguous closing tags inside passage bodies stop native conversion to
avoid silently dropping content.

### Reproduce on Linux

Use the web archive from the [Twine 2.12.1 release](https://github.com/klembot/twinejs/releases/tag/2.12.1). The following commands assume the archive is in the checkout root. The test uses Google Chrome and an isolated Playwright installation. Only run the browser harness with reviewed test fixtures. Twine executes story code in the browser.

```sh
echo '999ebc7ddad3bfd4929948d6e62f9ce499c0ff97db87fc114bf1c6a6c37512d3  twine-2.12.1-web.zip' | sha256sum -c -
mkdir -p target/twine
unzip twine-2.12.1-web.zip -d target/twine
npm install --prefix target/twine --ignore-scripts playwright-core@1.56.1
python3 -m http.server 18779 --bind 127.0.0.1 -d target/twine/web
```

In another terminal, choose a new output directory for each invocation. Stop the server when finished.

```sh
export NODE_PATH="$PWD/target/twine/node_modules"
export QT_NOVEL_BROWSER=/usr/bin/google-chrome
out=$(mktemp -d)/reference
node sdk/check-sugarcube.cjs crates/qt-novel/tests/fixtures/sugarcube-roundtrip.twee "$out" 2
cmp "$out/trace.json" crates/qt-novel/tests/fixtures/sugarcube-original.json
QT_TWINE_REFERENCE_HTML="$out/published.html" cargo test -p qt-novel --test twine_native --test sugarcube
```

### Native preview boundary

`TwineSource::parse` preserves the original input, including special passages, independently of the static converter. Twee body ranges are UTF-8 byte offsets. The HTML tokenizer decodes passage entities and keeps the story's own script and style text inert. For published HTML, `TwinePassage::source_range()` identifies the raw encoded body in the original source. The editable `body_range` remains exclusive to Twee. Synthetic style passages have no passage node or source range. Passage IDs derive from IFID and name, so reordered exports retain their identities. Renames still need reconciliation.

`TwineSource::sugarcube` compiles the fixture subset. The player uses declared Boolean and signed 32-bit integer variables, same-type literal assignments, checked counter addition, Boolean guards, integer comparisons, ordered conditional prose, print, plain links and quoted links with click-time assignments. Each visible choice has its own index. The 512-move preview history supports Back. Saves replay visible indices against the original source digest. Unsupported macros, unresolved targets, comments and script-bearing stories block this preview. The source remains available for inspection. This parser does not implement the full SugarCube wiki language.

### Ordered conditional branches

QT takes the first matching `if` or `elseif`, then falls back to an optional `else`. **Inspect choices** retains the earlier conditions that must fail for a later choice to appear. [Edit story state](workspace-examples/sugarcube-branches.png) shows each condition in source order. Editing a threshold preserves the comparison operator and surrounding text.

Use a declared flag such as `$key`, `not $key` or `!$key`. Compare counters to signed 32-bit decimal literals using `is`, `eq`, `==`, `===`, `isnot`, `neq`, `!=`, `!==`, `lt`, `lte`, `gt`, `gte`, `<`, `<=`, `>` or `>=`. Separate tokens with spaces. AND (`and`, `&&`) binds before OR (`or`, `||`). Each `elseif` counts toward the 12-level nesting limit. Parentheses, leading-zero integers such as `010` and general JavaScript expressions are outside native preview.

The [branch fixture](../crates/qt-novel/tests/fixtures/sugarcube-branches.twee) gives the key a different description at one, two and three coins. Without the key, only the rope description appears. QT matched the [14 visits](../crates/qt-novel/tests/fixtures/sugarcube-branches.json) from Twine Play and published SugarCube with the original source, [returned Twee](../crates/qt-novel/tests/fixtures/sugarcube-branches-returned.twee) and published HTML. In isolated Write, lowering Gate’s **$coins above** threshold from 2 to 1 changed only that numeric token in the export. QT showed Unlock with a warm key at two coins. Reimporting the export into Twine confirmed the same threshold, click-time key consumption, Back and locked route across 12 visits in Play and published HTML.

To repeat the original run with the server and browser settings above, run

```sh
out=$(mktemp -d)/branches
node sdk/check-sugarcube.cjs crates/qt-novel/tests/fixtures/sugarcube-branches.twee "$out" 3
cmp "$out/trace.json" crates/qt-novel/tests/fixtures/sugarcube-branches.json
QT_TWINE_BRANCHES_HTML="$out/published.html" cargo test -p qt-novel --test sugarcube
```


The native tests compare normalized prose, visible choices in order, passage and both variables for each visit. The original and edited runs below cover the domain library and the registered Novelist UI.

## Edited story gate

Used an isolated Linux display with three local projects and a fresh Twine web library. Novelist opened the original Twee and [published HTML](workspace-examples/sugarcube-stocktwo.png) without creating a manuscript index. In the first project, changed the Gate sentence to “A brass key gleams in the café light.” and changed the Unlock comparison to `$coins >= 3`. The [export](workspace-examples/sugarcube-exported.png) differed from the input only on these two lines. Disabling the package from the CLI [blocked a stale export](workspace-examples/sugarcube-denied.png). Re-enabling allowed a new file. The original was byte-identical to the fixture.

Twine Play and published HTML agreed across [14 edited visits](../crates/qt-novel/tests/fixtures/sugarcube-edited.json). The key route withheld Unlock at two and offered it at three. Unlock consumed the key. Back and [Resume](workspace-examples/sugarcube-resume.png) restored three coins and the key. After Restart, the [rope route](workspace-examples/sugarcube-rope.png) withheld Unlock at three. The published file, returned source and exported source contained none of the test markers placed in the notebook, Writer Style, story ledger and route-review paths.

Opened [Twine’s returned Twee](../crates/qt-novel/tests/fixtures/sugarcube-edited-returned.twee) in the third project and checked the [two-coin](workspace-examples/sugarcube-returntwo.png) and [three-coin](workspace-examples/sugarcube-returnthree.png) states in the narrow dock. Twine reordered passages and added default geometry for StoryInit. The compatibility test compares by stable ID, including the original IFID, title, declared start, format, tags, original map geometry and edited bodies.

With the local web server and Playwright setup above, run the same check on the new file. Set `edited` to the exported Twee path.

```sh
result=$(mktemp -d)/edited
node sdk/check-sugarcube.cjs "$edited" "$result" 3
cmp "$result/trace.json" crates/qt-novel/tests/fixtures/sugarcube-edited.json
QT_TWINE_EDITED_DIR="$result" cargo test -p qt-novel --test sugarcube
```

## Check compatibility by passage

In **Write → Manuscript → SugarCube 2**, open a local source and choose
**Check compatibility**. The registered Novelist worker checks a copy of
the current draft under the publishing grant. It never executes imported
scripts. Follow a passage link to select its source. Editing a body,
applying map changes or accepting a reimport clears the report. Recheck
after making corrections. Preview and export always validate independently.

The report identifies multiple missing destinations, invalid click-time
assignments and unsupported expressions in one passage. An unresolved
condition flags the choices that depend on it in both branches. The link
shows the passage, line and choice label when available. Select it to
highlight the bad expression in the current text. Positions use the
decoded passage body, including unsaved edits, so encoded HTML entities
do not shift the selection.

Checks continue only at known token boundaries. Malformed structure,
unsupported declarations and ambiguous markup can stop analysis of that
passage. Invalid initialization clears partial variable state before checking
dependent passages. An incompatible format or failed conversion may prevent
passage analysis altogether. The report is bounded to 512 details and a
limit notice. The 512-passage and 8,192-item limits still apply. Compatibility
checking cannot authorize execution or publication. Local images still
require separate review.

In [the repeated-label check](workspace-examples/sugarcube-choice-review.png),
both broken choices were named Cross. The source had CRLF line endings and
a preceding “Café”. Selecting the line 3 issue highlighted only the second
link. After replacing it, export refused the unresolved line 2 link. After
both corrections, the new Twee differed from the original only in the two
selected ranges. **Check and play** followed the remaining Sail link to Pier.

Opened the fresh Twine publication in Write and introduced a typo in the
coin increment for Search the wreck. The [assignment link](workspace-examples/sugarcube-setter-review.png)
selected the entire faulty setter across a wrapped line, leaving the key
assignment and second choice untouched. Correcting it returned the draft
to zero edits. Playing Search the wreck reached Gate with the key and one
coin. The full published HTML still matched the original byte for byte.

In a fresh Linux project containing only `story.twee`, the
[Write report](workspace-examples/sugarcube-compatibility.png) showed
Gate's unsupported display macro and Pier's missing destination together.
**Check and play** refused the draft. Following Gate and replacing the macro
left only Pier on recheck. Replacing its unresolved link cleared the last
blocker. Native play then reached the unsaved Gate ending from Quay.
After closing QT the source hash matched and no project file had been
created. Integration tests exercise the same checks on Twee and published
HTML, including mixed story scripts and passage issues, failed initialization
and refusal to publish invalid edits.

## Edit story state

Select **Edit story state** above the passage source. The [Gate example](workspace-examples/sugarcube-state.png) shows the two requirements on line 4 and what happens when the reader selects Unlock. The controls edit existing supported syntax. Use StoryInit for initial Boolean and signed 32-bit integer values. For an existing condition, choose a declared variable of the same type or edit the minimum. A single compatible variable appears as a fixed name. For a quoted link, change the literal assigned on click or the amount added to a counter. To change the operation, add a variable or write a new condition, edit the source.

The compiler supplies the locations in source order. Apply checks the draft and disk revisions, replaces only changed tokens, then validates the resulting story before updating the dock. If a file changes during review, cancel and use **Reimport changes**. Temporary map test values never enter this form. A successful edit clears earlier play checkpoints.

In isolated Write, a disk change blocked Apply and Cancel kept the original StoryInit. A separate run applied an initial key and five coins and verified them at Quay. Setting Circle to add two and Unlock to retain the key reached Open with the key. Restoring those effects and changing the threshold from two to three produced a one-digit diff in the exported Twee. In QT, Unlock appeared at three coins with the key, consumed it, and Back restored it. Stock Twine 2.12.1 Play and published SugarCube 2.37.3 agreed across 14 visits, including the locked route without a key, Back and save/resume. [State authoring tests](../crates/qt-novel/tests/sugarcube_state.rs) cover parallel links, variable types, Unicode, unsupported syntax and stale edits.

## Combine several Twee files

In **Write → Manuscript → SugarCube 2**, choose **Combine Twee files**. The [picker](workspace-examples/sugarcube-parts.png) lists known Explorer paths. Expand a directory in Explorer or type a project-relative path to add another file. Select 2–128 visible UTF-8 `.tw` or `.twee` files, totalling at most 16 MiB of combined text. Each file must start with a header after any byte order mark and blank lines. Include one StoryTitle, one StoryData and unique passage names across the set. The order controls the combined source. StoryData still controls the starting passage.

The source label follows the selected passage through local renames. A new passage belongs to the draft. Reimport compares the original ordered set and reports passage moves by file number. Changing any member, even moving an unchanged passage across a file boundary, requires a new review before export. The recovery copy preserves the ordered file list. Export creates a single new file. To use a different set, save your draft and open a fresh selection.

Theme review resolves PNGs beside the file containing the stylesheet. Playable HTML embeds reviewed PNGs. A combined Twee export keeps relative URLs verbatim. Place the output beside the original stylesheet or arrange the same relative asset paths before playing elsewhere.

The isolated desktop run split The Lantern Gate into story.twee, quay.twee and gate.twee. Moving Quay above Gate set the intended source order. An external edit to Open in gate.twee blocked export. **Reimport changes** kept the local Quay edit and accepted the changed ending. All three source hashes matched after export. Search, Circle and Unlock reached Open with two coins and the key consumed. Twine 2.12.1 Play and published SugarCube 2.37.3 agreed across 12 visits. The returned Twee retained both edits without source paths. [Source and revision checks](../crates/qt-novel/tests/twine_parts.rs) · [Stylesheet and image checks](../crates/qt-novel/tests/twine_theme.rs)

## Select a story from a Twine library

Use **Browse Twine archive** on a local HTML library of up to 16 MiB and 1,024 stories. The [story list](workspace-examples/sugarcube-archive.png) shows title, story format and IFID. Repeated titles are allowed. Missing names, missing or duplicate IFIDs and incomplete or nested story boundaries stop import. The browser indexes HTML without running scripts. Only the chosen member goes through the single-story parser and the existing preview limits.

QT checks the whole file when selecting the story, applying incoming changes, reviewing assets and exporting. A sibling edit also invalidates the revision. Compare the new archive to the draft by IFID, even if the selected story has moved. Export creates one new file and leaves the archive untouched. The static Markdown importer still expects one story.

An isolated Twine 2.12.1 library contained The Lantern Gate and Harbour Lights. A sibling edit after browsing blocked selection. After opening The Lantern Gate in isolated Write and editing Quay, reversing the archive order blocked export. Reimport retained the Quay edit. The exported Twee kept the Lantern Gate IFID and omitted the sibling title, IFID and marker. A fresh QT process played the edited Quay through Search, Circle and Unlock. Twine Play and the published SugarCube 2.37.3 player agreed across 12 visits, including both routes, Back and save/resume. [Archive regression tests](../crates/qt-novel/tests/twine_archive.rs) cover repeated titles, inert script and style content, concurrent edits, malformed archives and stale decisions.

## Recover a story and review a returned export

**Export Twee** preserves the last exported text as a second comparison base. Use **Reimport changes** to compare with the original file or ordered set. For a copy edited in Twine, enable **Compare against last Twee export** and enter the returned path. The comparison replays only map changes made since that export. Cancel keeps the original inputs. Apply switches to the returned source. Export again to establish a new export base. Playable HTML exports leave the Twee base unchanged.

Each project has one private working copy under the QT agent home in `recovery/<project-id>.twine.json`. The background writer combines pending saves. Wait for **Recovery copy saved locally**. An abrupt stop can lose work since the last acknowledged save. The record includes story text, the ordered file list or selected archive member, logical passage IDs, map changes, unsaved bodies and the selected passage. It excludes pending review decisions, playtest state and unapplied controls. The encoded limit is 96 MiB.

On restart, expand SugarCube 2 and check the [recovery offer](workspace-examples/sugarcube-recovery.png). Missing or changed files trigger a warning. Recover to inspect the text, then restore missing inputs or reimport before exporting. **Close** clears the copy after any required discard confirmation. If another window owns recovery or a record is unreadable, **Continue without recovery** leaves the existing copy alone. Explicitly export any work in that session.

In isolated Write, the Open passage read “the door opens.” at export, “the door shuts.” locally and “the door creaks.” in the returned file. The process was killed after choosing the incoming version but before Apply. A changed original triggered the warning. Recovery restored Open and the unsaved local text. The [repeated review](workspace-examples/sugarcube-export-base.png) showed all three values and required a fresh choice. Both input hashes were unchanged after Apply.

Separate restarts recovered a [three-file draft](workspace-examples/sugarcube-recovered.png) in order and the second story of a Twine library with the library temporarily removed. After restoring the library, export included the selected IFID and edited text only. Disabling Novelist from a second CLI stopped a live window’s next recovery write. The previous checkpoint hash stayed intact. Explicit discard and clean Close removed the record. [Recovery tests](../crates/qt-novel/tests/twine_recovery.rs) cover writer exclusion, project separation, renamed passages, invalid records, symlinks and conflict evidence.

## Review an incoming revision

In **Manuscript → SugarCube 2**, open the original file and edit a passage. Under **Reimport changes**, choose the revised project file or leave the original path to compare an external edit in place. **Compare with draft** compares incoming passages and unsaved local bodies to the last opened or applied source. Review text, map, order and membership changes. For [each conflicting body](workspace-examples/sugarcube-review.png) keep the draft, take the incoming version or edit a merged body. Cancel leaves the draft unchanged.

**Apply to draft** recompiles the merged story and rereads the incoming source before switching the in-memory base. It clears incompatible play checkpoints. **Export Twee** is still a separate new-file operation. The recovery copy retains the working draft and its comparison base across restarts.

### Confirm external renames

QT checks the story IFID and matches unchanged names. When playable names disappear and others appear, [Match renamed passages](workspace-examples/sugarcube-rename-review.png) starts with **No match**. Choose one new name per renamed passage and check the excerpts. Leave unrelated additions and removals unmatched. A removed passage with local edits needs a match before you can continue. Cancel if you need to correct the incoming file.

**Review changes** checks the incoming bytes again. QT retargets parsed links in the original and local versions before comparing them with incoming text. A concurrent edit appears under the new name. Confirmed identities survive later comparisons and recovery of the same draft. A fresh open derives identities from the IFID and current names.

In isolated Write, Cancel kept the unsaved Gate draft. Changing the incoming file while matching stopped review. After a fresh comparison, matching Gate to Arch and choosing **Keep draft** selected Arch with the local prose intact. Cross and Wait both reached Arch from Quay in preview. Both input hashes matched their originals after the run. The new export differed from incoming only on the chosen line.

In the isolated Linux run, changed Quay in both editors, moved it to 125,275 and changed Open externally. Cancel kept the local draft. A second external write during review stopped Apply. After a fresh comparison the [merged preview](workspace-examples/sugarcube-merged.png) retained both links to Gate. A byte diff against incoming showed only the resolved Quay line. No novel.json was created.

## Navigate the passage map

Choose **Passage map** above the passage list to compile the current draft without running it. Select a node or follow a choice to open its source. The list remains available for keyboard navigation and StoryInit. The map uses the imported coordinates, spaces out collisions and supplies temporary positions for missing coordinates. These display adjustments leave the source unchanged. Scroll inside the map for larger layouts. Editing a passage hides the stale map. Open it again to inspect the changed routes.

The [Quay view](workspace-examples/sugarcube-map.png) shows two separate choices on one connection. Only Search the wreck changes the key and coins. The [Gate view](workspace-examples/sugarcube-routes.png) shows the loop and the guarded Unlock choice, including its key reset. These are all authored choices in the supported subset. The playable preview shows only choices currently permitted by story state.

Checked in the isolated Write layout at 1320 × 880 with the reimported coordinates. Selected Gate, followed Unlock to Open and added a link back to Quay in source. Rebuilding reflected the new route without writing to the original file. Long straight connections may cross other nodes. Use the route list to disambiguate them. Use the controls below the map to modify the selected passage.

## Edit passage structure

Open **Passage map** and select a node. **New passage** creates a blank passage at the chosen coordinates. **Connect** appends a labeled choice to an existing destination, including the same passage. **Properties** lets you rename the selection, update its tags, change map coordinates or choose the story start. Editing a property affects the open draft. Use **Export Twee** to write a new file.

A rename updates parsed link targets in both branches of conditionals, choice macros and ordinary wiki links. It keeps labels, setters and prose intact. A bare link gains an explicit label to keep its original wording. The editor preserves the selected passage ID through local renames and replays map changes over disjoint incoming changes. A changed target body or conflicting property blocks structural replay. Passage IDs follow the draft through renames and recovery. A newly opened file derives IDs from its IFID and current passage names. This version cannot automatically match arbitrary external renames, and it does not embed private identity data in an export.

In an isolated Write project, renamed Gate to Arch, created Pier, set it as the start, appended Walk on to Quay, set the opening tag and moved Pier to 100,100. The original file stayed unchanged. A new QT process [opened the export at Pier](workspace-examples/sugarcube-pier.png). Search reached Arch with one coin and a key. The loop [revealed Unlock at two coins](workspace-examples/sugarcube-arch.png). Unlock consumed the key and reached Open. After restart, Walk past reached Arch with no key and zero coins. The [native tests](../crates/qt-novel/tests/twine_arrange.rs) cover pending edits, identity reuse, concurrent moves, empty passages, Unicode, CRLF, duplicate names, all four supported wiki link forms and stale export.

Stock Twine 2.12.1 also imported and published this exact map export. In isolated Chrome, SugarCube 2.37.3+10338 started at Pier with IFID `FCC145A7-F132-4D4D-B10E-8876CC2CD3F0`. Walk on reached Quay. Search the wreck reached Arch with one coin and the key, with Unlock hidden. Circle the harbour revealed Unlock at two coins. Unlock reached Open with two coins and no key. In a fresh browser context, Walk past reached Arch without a key or coins.

## Test a passage with temporary state

In **Passage map**, select a playable passage and expand **Test from here**. The controls start with the story's initial flags and signed integer counters. Adjust them or choose **Reset variables**, then **Start test**. This simulates arrival at the passage without replaying earlier choices. **Inspect choices** shows which links are available, [which are hidden](workspace-examples/sugarcube-test.png), their conditions and the effects of clicking them. Only available links can be played.

Back restores the previous visit. Restart returns to the selected entry with the requested values. Save position and Resume use a separate temporary checkpoint that expires on **Edit source**. Regular play keeps its own position. The native player rejects checkpoints for a different story revision, entry or variable set.

Checked in an isolated 1320 × 880 Write window. With two coins and no key at Arch, Unlock was hidden. Enabling the key made Unlock available. It consumed the key on arrival at Open. Saved there, went Back to Arch with the key, resumed at Open without it and restarted at Arch with it. **Edit source** followed by **Check and play** returned to Pier without coins or a key. Both original and exported Twee files retained their exact hashes. This test uses QT's bounded native preview. Stock Twine handled HTML publication separately.

## Export a playable SugarCube story

In Write, open **Manuscript → SugarCube 2**, load the supported story, then expand **Playable HTML**. Choose a new project-relative `.html` path and select **Export playable HTML**. The [desktop export](workspace-examples/sugarcube-html.png) includes the open passage edits and all story passages, including unreachable ones. Review the complete source before sharing it. Open the result in a browser only if you trust the story. QT does not launch it automatically.

QT uses the [bundled format](dependencies.md#offline-story-formats) and never copies an imported HTML wrapper or executes a project-supplied compiler. A changed source, existing output, pending restore or unsupported story stops publication. Script, annotation, private and unsupported media passages are rejected. Stylesheets follow the [offline theme review](#offline-story-themes). The player contains no notebook, workspace, checkpoint or temporary test state. See [Linux target playback](#play-in-sugarcube-on-linux) for the in-dock player. Inline media and broader CSS remain open.

### Browser verification

Exported the original Lantern Gate fixture from the isolated Write dock and played that file offline in a fresh Chrome profile. The 12 visits matched the stock Twine 2.12.1 reference for passage, prose, choices, variables and endings, including Back, Resume, Restart and the branch without the key. To reproduce with Playwright Core and a sandboxed Chrome installation, use the trusted fixture and a fresh output directory.

```sh
node sdk/check-sugarcube.cjs /path/to/original.html /tmp/qt-original-trace 2 --qt-html
```

Also opened the rearranged Pier story, added “low tide” in the draft and exported it directly to HTML. QT reopened the file at Pier with the added text. Isolated Chrome 159.0.8154.112 reported SugarCube 2.37.3+10338 and the original IFID. Both routes matched the stock map export across eight visits. Back and slot save/load restored the two-coin Arch state with its key. The two input Twee files retained their hashes.

## Offline story themes

Add a single dedicated stylesheet passage to a supported Twee story. The following example uses a 640 × 320 PNG in the story's `art` directory.

```twee
:: Theme [stylesheet]
body .passage {
  color: #eecc88;
  background-image: url("art/sky.png");
  background-size: cover;
  background-repeat: no-repeat;
}
```

Open **Playable HTML → Review theme**. [Check the file names and thumbnails](workspace-examples/sugarcube-theme-review.png), then choose **Include and export HTML**. The worker checks the story and image revisions again before publishing. If either changed, review the new inputs. Exporting Twee preserves relative references. Keep the same folder structure when moving that source.

The HTML player embeds the decoded PNG pixels without the original image metadata. On HTML reimport the stylesheet appears as an editable source entry with embedded data URLs. The [map shows only playable passages](workspace-examples/sugarcube-theme-map.png). QT's native preview ignores visual styling.

Supported selectors are `body`, `body .passage`, `#story`, `#passages`, `.passage`, `.passage a` and `a`. Use three or six hexadecimal digits for `color` and `background-color`. Backgrounds support double-quoted PNG URLs, `cover`, `contain` or `auto` sizing and `repeat` or `no-repeat`. Use visible relative paths made of letters, numbers, underscores, hyphens and dots with a lowercase `.png` extension. Only files below the story directory are eligible. Up to eight references are allowed. Each PNG is limited to 2048 × 2048 and 4 MiB. The packaged stylesheet including all encoded images must fit in 4 MiB.

Verified the example above on the original Lantern Gate fixture in an isolated Write window. The source and image hashes stayed unchanged. [Chrome rendered the embedded image](workspace-examples/sugarcube-theme.png) with other requests blocked. The browser check decoded the image at 640 × 320, verified the computed color, size and repeat settings, then matched all 12 visits against Twine. Reproduce using the fixture with the stylesheet above, the indicated PNG dimensions and a new output directory.

```sh
node sdk/check-sugarcube.cjs /path/to/theme.html /tmp/qt-theme-trace 2 --qt-theme
```

## Shared passages

The [shared Lantern Gate fixture](../crates/qt-novel/tests/fixtures/sugarcube-includes.twee) places the description and counter in **Gate detail**, which includes **Gate choices**. During playback the current passage remains **Gate**. A shared choice inherits the conditions at its insertion point. If the same choice appears in both arms of an `if`, **Inspect choices** evaluates each occurrence separately. A choice changes state only when followed. Rename patches the quoted target in its own source passage. Export keeps each passage separate.

Use a single double-quoted, literal playable passage name. Native preview and publishing reject dynamic targets, missing passages, extra wrapper arguments and cycles, including those inside inactive branches. QT checks all possible entry passages together, counting repeated uses toward the limits of 8,192 expanded items and 16 MiB of passage bodies. At most eight nested includes are allowed per path.

Stock Twine Play, published SugarCube and QT’s standalone player matched the same [14 visits](../crates/qt-novel/tests/fixtures/sugarcube-branches.json) as the inline version. Native playback also matched the [Twee returned by Twine](../crates/qt-novel/tests/fixtures/sugarcube-includes-returned.twee) and a renamed shared passage. With the local Twine server and browser settings above, repeat the check in a fresh directory.

```sh
out=$(mktemp -d)
node sdk/check-sugarcube.cjs crates/qt-novel/tests/fixtures/sugarcube-includes.twee "$out/stock" 3 --includes
QT_TWINE_INCLUDES_HTML="$out/stock/published.html" QT_TWINE_INCLUDES_EXPORT="$out/player.html" cargo test -p qt-novel --test sugarcube
node sdk/check-sugarcube.cjs "$out/player.html" "$out/qt" 3 --qt-includes
```

## Starting values

The [startup version](../crates/qt-novel/tests/fixtures/sugarcube-init.twee) of The Lantern Gate declares the key in a passage named Keys with the tag `init`. StoryInit sets the coin count. Both are available in the passage list. Open either to change the starting values. Neither is a destination in the passage map.

Use separate, unique literal assignments for each variable. This keeps the result independent of startup order. Executable startup logic and overriding an earlier assignment are outside the native subset. Harlowe tags follow their own format.

Twine 2.12.1 Play and its published HTML agreed on [12 visits](../crates/qt-novel/tests/fixtures/sugarcube-init.json). The trace matched the original Lantern Gate with both declarations in StoryInit. The [isolated Write check](workspace-examples/sugarcube-startup.png) selected Keys, opened its starting flag and played at Quay with a false key and zero coins. The original Twee stayed unchanged.

Run the [inventory commands](#inventory-choices) with `sugarcube-init.twee`, `--init`, `QT_TWINE_INIT_HTML`, `QT_TWINE_INIT_EXPORT`, `--test sugarcube_init` and `--qt-init` for the equivalent startup check. The isolated desktop harness `sdk/check-sugarcube-images.py` also accepts `--init` or `--inventory`.

## Inventory choices

The [inventory version of The Lantern Gate](../crates/qt-novel/tests/fixtures/sugarcube-inventory.twee) stores the key in an array. Declare an empty inventory in StoryInit with `<<set $bag to []>>`. Inside a quoted link, `<<run $bag.pushUnique("key")>>` adds the item once and `<<run $bag.delete("key")>>` removes it. Use `<<if $bag.includes("key") and $coins >= 2>>` to show the choice. Negative membership accepts `not` or `!`. Inventory changes run when a choice is taken.

To start with supplies, put `<<set $bag to ["rope", "Compass_2"]>>` in StoryInit or a passage tagged init. The native player keeps the written order. **Test from here** also offers names that appear only in the initial list. Supply distinct double-quoted names without escapes. The 64-name limit includes starting items and every item referenced by choices and conditions. Change items during play with the supported choice operations.

The [packed story](../crates/qt-novel/tests/fixtures/sugarcube-packed.twee) adds a key after the two starting items. Unlock requires three items, the key and two coins. The [stock trace](../crates/qt-novel/tests/fixtures/sugarcube-packed.json) matched native playback of the original, returned Twee and stock HTML, and offline playback of QT HTML across 12 visits, including Back and slot resume. To repeat the commands below use `sugarcube-packed.twee`, `--packed`, `QT_TWINE_PACKED_HTML`, `QT_TWINE_PACKED_EXPORT` and `--qt-packed`.

To empty the entire inventory when the reader follows a link, put `<<set $bag to []>>` inside that link. This requires a previously declared inventory. To replace the contents in order, use `<<set $bag to ["token", "Map_7"]>>`. The literal names follow the same rules as starting supplies. Computed arrays remain outside native playback.

In the [replacement story](../crates/qt-novel/tests/fixtures/sugarcube-replace.twee), Unlock trades three items for token and Map_7 in that order. Back and slot resume recover the original three. The [12 stock observations](../crates/qt-novel/tests/fixtures/sugarcube-replace.json) matched Play, published HTML, native replay of original and returned source and both HTML files, and QT HTML in offline Chrome. Use `--replace`, `QT_TWINE_REPLACE_HTML`, `QT_TWINE_REPLACE_EXPORT` and `--qt-replace` with the commands below.

In the [reset story](../crates/qt-novel/tests/fixtures/sugarcube-reset.twee), Unlock changes the count from three to zero. Back and slot resume recover the three items in order. The [12 stock observations](../crates/qt-novel/tests/fixtures/sugarcube-reset.json) matched Twine 2.12.1 Play and published SugarCube 2.37.3, QT replay of original and returned Twee and stock HTML, and offline Chromium playback of QT HTML. Repeat the commands below with `sugarcube-reset.twee`, `--reset`, `QT_TWINE_RESET_HTML`, `QT_TWINE_RESET_EXPORT` and `--qt-reset`.

On the isolated [Linux Write desktop](workspace-examples/sugarcube-reset.png), the player showed the count dropping from three to zero, with an empty array in the variable inspector. Back restored three. Repeat with `python3 sdk/check-sugarcube-images.py QT OUT CLI --reset` using a fresh output directory.

Use `<<print $bag.length>>` to display the number of items and `<<if $bag.length >= 1>>` to check it. A count is read-only and follows the current inventory through Back and resume. The native parser accepts the same comparisons with literal integers as counters. It refuses property chains, computed access, scalar counts and assignments to the count.

The [count fixture](../crates/qt-novel/tests/fixtures/sugarcube-count.twee) matched [12 stock visits](../crates/qt-novel/tests/fixtures/sugarcube-count.json) in native replay and QT’s offline HTML. The isolated Linux Write player showed one at Gate, [zero after Unlock](workspace-examples/sugarcube-count.png) and one after Back. The disk source stayed unchanged. To repeat, use the inventory commands below with `sugarcube-count.twee`, `--count`, `QT_TWINE_COUNT_HTML`, `QT_TWINE_COUNT_EXPORT` and `--qt-count`. Keep the same Rust test target.

Edit the operations in passage source. The form still edits ordinary flags and counters. [Test from here](workspace-examples/sugarcube-inventory.png) lists named items as checkboxes alongside temporary scalar values. A test checkpoint belongs to that starting passage and those values. Item names begin with an ASCII letter and contain only ASCII letters, digits and underscores. Each name is at most 64 bytes. Each inventory has at most 64 distinct names. Dynamic arguments, duplicate entries, computed or mixed arrays, direct array printing and general JavaScript remain outside this subset.

In a fresh Twine 2.12.1 library, Play and the published HTML produced the same [12 visits](../crates/qt-novel/tests/fixtures/sugarcube-inventory.json) under SugarCube 2.37.3+10338. Calling pushUnique twice produced one key. Unlock removed it. Back and slot resume restored it. The Walk past route reached two coins without the key and never showed Unlock. QT replayed the original, returned Twee and stock HTML. Offline Chromium matched QT's exported story against the same trace.

With the stock web application running as in the reference run, use a new directory for each browser output.

```sh
export NODE_PATH="$PWD/target/twine/node_modules"
out=$(mktemp -d)
node sdk/check-sugarcube.cjs crates/qt-novel/tests/fixtures/sugarcube-inventory.twee "$out/stock" 2 --inventory
QT_TWINE_INVENTORY_HTML="$out/stock/published.html" QT_TWINE_INVENTORY_EXPORT="$out/qt.html" cargo test --locked -p qt-novel --test sugarcube_inventory
node sdk/check-sugarcube.cjs "$out/qt.html" "$out/actual" 2 --qt-inventory
```

## SugarCube 2.37.3 support matrix

This matrix applies to QT's Novelist workbench and Twine 2.12.1. Source inspection preserves more constructs than native playback accepts. Review the [native tests](../crates/qt-novel/tests/sugarcube.rs), [map tests](../crates/qt-novel/tests/twine_arrange.rs) and [theme tests](../crates/qt-novel/tests/twine_theme.rs) for the checked cases.

| Feature | Import and editing | Native preview | Standalone HTML |
| --- | --- | --- | --- |
| One Twee or Twine 2 HTML file | Original retained, HTML edits convert to Twee | Supported subset | Bundled 2.37.3+10338 runtime |
| IFID, title, start, tags, size, position, zoom, tag colors | Preserved where present, selected map properties editable | Start and routes | Emitted as Twine story data |
| Plain links, quoted links with setters, self-loops and parallel routes | Source and map, typed retargeting on rename | Visible choices in source order | Stock reference and rearranged routes checked |
| [StoryInit and init passages](#starting-values) with flags and counters, literal assignment, addition and print | Typed initial values, conditions and choice values, source editing and temporary test overrides | Typed and checked, 512 moves | Stock reference checked, runtime number semantics apply |
| Ordered if/elseif/else, negated flags, counter comparisons, and/or | Preserve source and adjust thresholds | [Bounded conditional grammar](#ordered-conditional-branches), including hidden choices | Branch fixture checked in Twine Play and published HTML |
| Back, restart and position saves | No save data exported | Session-local, bound to revision and test configuration | Browser slots and history, independent of QT saves |
| One supported stylesheet and PNG backgrounds | Source editor and thumbnail review | Plain prose only | Computed style and embedded PNG verified |
| [Static passage includes](#shared-passages) | Shared source and quoted target rename | Nested prose, conditions, counters and choices | Stock and QT exports checked |
| [Static inline PNGs](#inline-pngs) | Passage source and thumbnail review | Omits the picture, keeps choices and prose | Reviewed image embedded in the HTML and private player |
| [Inventory choices](#inventory-choices) | Source editing, temporary item selection | Empty or prefilled inventories, literal membership, unique pickup, removal, choice-time replacement or reset and read-only count display and comparisons | Both routes and history matched stock |
| Custom scripts, widgets, unsupported CSS, other inline media, dynamic includes and other collection operations | Inert source inspection | Unsupported | Publication blocked for unsupported syntax |
| Twine HTML library and multi-file Twee | Explicit selection and reimport, one-story export | Selected story only | Both exports verified in stock Twine |
| Harlowe 3.3.9 | [Separate source adapter](novelist-harlowe-plan.md) | Pinned Harlowe runtime | Verified separately from SugarCube |

## Play in SugarCube on Linux

Open **Write → Manuscript → SugarCube 2** and load a supported local story. Choose **Play in SugarCube** to test the open draft, including unsaved passage edits. For a themed story, expand **Playable HTML**, choose **Review theme** and check the referenced images first. No HTML file is created. **Text preview** opens the native preview with disposable state overrides and hidden-choice inspection.

Click a rendered choice in the [browser passage](workspace-examples/sugarcube-player-start.png) or expand **Full text, choices and variables** for a text view with keyboard-accessible buttons. The host controls operate SugarCube history and browser slot zero. **Edit source** ends the session. Leaving this dock or project also discards its saves. Reopen to use a new profile. The player captures a frame on each action, with the width determined at startup. For passages taller than 2,048 pixels the full text and choices remain available below the frame. There is no continuous animation or general browser input.

On Linux QT looks for a local browser at `/opt/google/chrome/chrome`, `/usr/bin/chromium` or `/usr/bin/chromium-browser`. The tested Linux installation used Google Chrome 159.0.8154.112. The player starts a separate headless process with Chromium sandboxing enabled, a cleared environment, a private temporary home and an empty profile. QT supplies the same HTML bytes used for publication at a synthetic HTTPS origin over a private pipe. Browser request interception denies other requests, downloads are disabled and a content policy restricts the document. No HTTP listener, project URL, editor bridge or shell action is available to the story. Only supported stories are accepted. This is a browser isolation boundary, not a system-wide network namespace.

### Linux player verification

Run the browser-dependent regression separately on a Linux machine with a sandbox-capable Chrome installation.

```sh
cargo test --locked -p qt-app --bin qt stock_trace_in_private_player -- --ignored
```

Compared 12 visits with the stock reference, including choice order and visibility, prose, variables, both branches, the loop, Back, slot resume and restart. Checked link bounds, the synthetic origin, denied remote, local-file and loopback fetches, owner-only profile permissions and removal after shutdown. In an isolated 1320 × 880 Write window, reviewed the background, followed the rendered links from Quay and [revealed Unlock at two coins](workspace-examples/sugarcube-player.png). Disabling Novelist from a second process stopped an idle player before reload. Switching to Assistant, leaving for Portfolio to open another project and closing the application each removed the temporary profile. A fresh session started at Quay.

QT does not bundle a browser. Forced process termination can leave temporary files behind.

## Windows private player

The Windows source uses a system-wide installation of Google Chrome at `C:\Program Files\Google\Chrome\Application\chrome.exe`. Both SugarCube and Harlowe use the same browser connection. Editing, native SugarCube preview and HTML publication remain available without Chrome. The [95dadd3a Windows packages](../PLAN.md#windows-release-from-dell) include this player.

QT creates a temporary home with a Windows access list restricted to the current user. The browser gets separate local and roaming AppData directories and a new profile. QT passes only two anonymous pipe ends through the Windows handle list, following [Chromium’s Windows pipe convention](https://chromium.googlesource.com/external/github.com/chromedp/chromedp.git/+/refs/heads/main/docs/decisions/2026-10-04-the-pipe-works-on-windows.md). Chrome starts in a job that terminates remaining processes when its handle closes. CDP reads and writes have bounded waits. Chrome keeps its sandbox and receives the shared player’s content policy and intercepted requests. QT starts no debugging server and provides no project directory, credentials or browser cookies.

On dell, Chrome 159.0.8154.113 started but never answered in the initial empty Windows home. Creating the AppData folders under the disposable home and setting the matching environment variables restored responses. The standalone MSVC test queried the browser version in a path with spaces. Three normal shutdowns and one forced job shutdown released the temporary profiles. Repeating the check with the production flags and private-directory ACL passed. A separate MSVC harness exercised the shared Browser open and evaluation code and read SugarCube 2.37.3+10338 and the opening Quay passage from The Lantern Gate. The release-mode QT test executable on dell then passed nine named browser tests in 70.96 seconds, including the stock SugarCube trace, inline media, Harlowe routes, prompts and direct gestures. Five named editor geometry tests passed separately. This checks the player and text code in the MSVC test binary. Packaged desktop playback still needs verification.

On 95dadd3a the release-mode Windows test binary matched 774 source hashes. After the SSH connection recovered, the logs in `target/p5-rc/owner389/receipts` passed the exact-name check for all nine player and five geometry cases. The interactive installer and graphics checks remain separate.

The [receipt checker](../sdk/check-private-player.py) runs the nine ignored player cases serially and five exact editor cases with `--include-ignored`. Four editor cases require fonts with Hebrew and Arabic support. The first Windows run exited successfully while skipping those four. The corrected run and an independent Linux run passed all 14 by name. The checker rejected absent, failed, ignored and zero-test samples.

```sh
python3 sdk/check-private-player.py --binary "$test_exe" --output "$fresh_logs"
python3 sdk/check-private-player.py --logs "$fresh_logs"
```

For the native player tests, run the following from the source tree with the supported browser installed.

```sh
cargo test --locked -p qt-app --bin qt manuscript::sugarcube::player -- --ignored --test-threads=1
```


### Inline PNGs

Place `[img[art/lantern.png]]` in a playable passage. Resolve the path beside the Twee file containing that passage. In **Playable HTML → Review theme**, check the image names and thumbnails, even when there is no stylesheet. Choose **Include and export HTML** to publish or **Play in SugarCube** on Linux to play the reviewed draft. Editing a passage invalidates the review. If an image changes before export or launch, review again.

The source and Twee export retain the path. The private player and standalone HTML use normalized PNG data URLs. Reopening published HTML recovers the embedded image, without the original filename. The [text preview](workspace-examples/sugarcube-text-preview.png) skips pictures and styles and displays a notice. It can follow choices before asset review. The isolated Linux check in `sdk/check-sugarcube-images.py` followed Quay to Gate, then returned to source, reviewed the PNG, opened the real player and verified that an external change stopped play. Use at most eight inline images, each at most 2,048 pixels per side and 4 MiB on disk. Each whole passage must fit 64 KiB after embedding. Use small illustrations. Linked pictures, remote URLs, hidden paths, parent paths and expressions are unsupported.

The Linux desktop check `sdk/check-sugarcube-images.py` verified the review step without a stylesheet. The offline browser decoded a 4 × 4 PNG at its original dimensions and followed **Search the wreck** from Quay to Gate. Native checks cover source and asset changes, edited drafts, HTML reimport and missing review.

## macOS private player

The source enables **Play in SugarCube**, Harlowe **Play from beginning**
and **Test from here** on macOS. This path is experimental. QT looks in
`/Applications/Google Chrome.app` first and then `/Applications/Chromium.app`.
It starts the executable under `Contents/MacOS` directly with an absolute,
disposable profile. A missing browser produces an installation message.
Source editing and HTML export remain available without a browser.

The Unix launcher passes the program name separately from the shell
command and uses a socket pair on descriptors 3 and 4. It clears the
inherited environment, sets the working directory, HOME and TMPDIR to a
private directory, and requests a mock keychain on macOS. The player
retains the browser sandbox, synthetic origin, request interception and
download restrictions. A hung browser gets a bounded graceful shutdown
attempt before process group termination. The mock keychain flag is enabled. No independent keychain access audit has been performed.

The Linux check used a disposable executable inside a bundle path with
spaces. It exercised missing-browser rejection, the profile argument,
bidirectional pipe, sandbox flags, an unresponsive child and cleanup.
The actual browser module and its test also passed Rust 1.98.1 compile
checks for `aarch64-apple-darwin` and `x86_64-apple-darwin` in a small probe
with the parent pointer enum and wheel limit. All dependency versions and
checksums matched the workspace lock. A full app cross-check stopped at
Apple compiler flags rejected by Linux cc. A later native arm64 run passed headless playback. The [release bundle](../packaging/README.md#apple-silicon-result) passed command-line startup. Interactive playback remains open.

The macOS CI step checks for an installed browser and rejects missing,
ignored, failed and zero-test results. To run the same browser check on a
Mac with its native build tools and an installed browser, use a shell
with pipeline failure propagation.

```sh
set -eo pipefail
cargo test --color never --locked -p qt-app --bin qt manuscript::sugarcube::player \
  -- --ignored --test-threads=1 --nocapture 2>&1 | tee qt-private-player.log
python3 sdk/check-private-player.py --player-log qt-private-player.log
```

The nine named tests cover both engines. Test the packaged app separately
through the authoring surface and check that the normal browser profile
and keychain remain untouched.

The [Unix transport receipt](workspace-examples/twine-unix/receipt.json)
records the module hash, the exact Linux tests and the limits of the
Apple target checks. The extracted Linux desktop `6a65c16f11b1` also
passed the live Harlowe wheel, reverse scroll, button activation and
grant revocation check. The single-log checker accepted the full browser
suite and rejected a log containing only the transport test.

## Unix player shutdown

Closing Play or Test asks the browser to finish writing its disposable profile. Previously, when the browser exited promptly, QT reaped it and skipped process-group cleanup. A renderer could still hold the private browser connection. In a Linux reproduction the leader echoed the complete close message and exited, but a separate one-second read timed out with OS error 11.

QT now observes the leader with `waitid` and `WNOWAIT` during the one-second grace period. The unreaped leader keeps the process group ID reserved. QT signals the private group before reaping the leader and dropping the profile. If the operating system reports no such child, QT skips signalling. The Windows job object and its separate file-sharing recovery policy are unchanged.

The regression uses a disposable executable with a six-second child retaining the pipe. It checks the exact close message, profile removal and end of stream after normal exit, nonzero exit and termination by signal. The separate hung-browser test still exercises the deadline. The scope is the launched process group during QT shutdown. This does not cover a forced exit of QT itself or a process that detached from the group.

The [shutdown receipt](workspace-examples/twine-unix/shutdown.json) records ten Linux repetitions in concurrent pairs, each exercising all three exits. The live test executable passed nine named Harlowe and SugarCube checks in 62.53 seconds and five editor geometry checks. The workspace test executable includes the additional signal case. Both use the same production module. Rust 1.98.1 checked the module and tests for arm64 and x86-64 macOS. Native Apple runtime behavior and installed builds remain open.


## Native Apple silicon playback

On macbook, macOS 26.6.2 arm64 with Rust 1.98.1 and Google Chrome 159.0.8154.113, the full qt-app test executable built from release inputs `3bd0a8d6547c`. The archive was the same one used on dell. The worker tests also used `sdk/fixtures/navigation-page.rhai` from that tree. The build used locked dependencies, three Cargo jobs, the required llama.cpp backend, no incremental compilation and no debug symbols. The executable SHA-256 was `e2e28ea70ac261456a12d1beef65a7d4f43d32d086a3bcf319294923402106f4`.

The [nine named player tests](workspace-examples/twine-unix/mac-arm64/player-tests.log) passed in 62.36 seconds, including both story formats, direct pointer and hold handling, Harlowe route replay, dialogs and expression lookup. All [five geometry checks](workspace-examples/twine-unix/mac-arm64/geometry-tests.log) passed. Recheck the captured named results with `python3 sdk/check-private-player.py --logs docs/workspace-examples/twine-unix/mac-arm64`.

The [transport run](workspace-examples/twine-unix/mac-arm64/transport.log) passed eight browser and three direct input checks. It skipped three opt-in browser tests that passed in the separate nine-case run. The hung child, bundle path with spaces, inherited renderer pipe and fragmented replies all ran on macOS. A scan after the suite found zero qt-story directories under /private/tmp. The [Page and Focus tests](workspace-examples/twine-unix/mac-arm64/page.log) passed eight cases. The [four worker checks](workspace-examples/twine-unix/mac-arm64/worker.log) and [Wasm calculation](workspace-examples/twine-unix/mac-arm64/kinematics.log) passed in separate native processes.

The [Novelist results](workspace-examples/twine-unix/mac-arm64/novelist.log) include 222 standard passes and three additional opt-in passes. The offline inventory and counter tests used a Chrome wrapper with the mock keychain and basic password store. The stock Bracken Pier case used the same HTML and returned Twee as the successful Windows check. The LibreOffice PDF test was not run.

Both [development executables](workspace-examples/twine-unix/mac-arm64/versions.log) reported 0.1.0 through `--version`. The desktop linker reported an oversized __eh_frame section that can affect exception unwinding. The subsequent optimized build did not emit that warning.

This covers the headless Chrome path in a native test executable. Interactive Finder launch, Gatekeeper, the interactive desktop, Keychain access auditing and Intel Mac execution remain unverified.

### Optimized inventory playback after keyboard changes

The [same optimized Linux desktop](novelist-harlowe-plan.md#optimized-linux-keyboard-and-player-checks) opened The Lantern Gate in Compose. In Play, Search the wreck reached Gate, the loop enabled Unlock, and Back restored the previous inventory. Selecting Gate on the passage map and choosing **Test from here** opened a [disposable Gate test](workspace-examples/harlowe-continuous/keyboard-routing/inventory-tested.png). Setting the key and typing 2 into Coins exposed Unlock with both values visible. In the separate reset run, the bag count went from three at Gate to zero at Open and back to three. Returning to source retained the passage. Each fixture retained its original Twee bytes, generated no novel metadata and issued no assistant requests.

Both `sdk/check-sugarcube-images.py QT OUT CLI --inventory` and `--reset` ran with separate private displays and fresh output directories. Packaged interactive Windows and macOS qualification remains open.

### Optimized private player and editor checks

The [named test receipt](workspace-examples/keyboard-desktop-tests.json) covers tree `13d0adc33511`. Both optimized test executables used for the 18 desktop keyboard cases also passed nine private Chromium cases and five bidirectional editor geometry cases. The player checks include both story formats, native prompt input, held pointer input, scripted reveals, diagnostics and a reviewed inline image. Geometry covers selection, hit testing and accessibility offsets. Recheck each log pair with `python3 sdk/check-private-player.py --logs DIRECTORY`.

Dell ran in Windows Session 0 with a fresh offline home and temporary directory. All 18 browser jobs reported zero active processes, excluding PowerShell’s duplicate diagnostic metadata. No private story directories remained. These runs exercise the native test executables. Installed interactive playback and physical display checks remain open.
