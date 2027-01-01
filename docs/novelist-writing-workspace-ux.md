# Novelist writing workspace

The first release milestone is a writer editing a branching passage and playing that exact draft from the same page. The next milestones make it easier to find a story, resume a manuscript and ask for a passage review. Track each milestone separately in [PLAN.md](../PLAN.md).

## N13a · Edit and test a Twine passage in the central editor

- Opening a supported story from Write opens one central story tab. The existing Narrative shortcut and Manuscript entry focus that tab. Keep the same open draft, selected passage identity, undo history, map positions and player across these entry points. An ordinary folder containing Twee or Twine HTML is sufficient.
- Give the tab two persistent, mutually exclusive views, **Passage source** and **Passage map**, plus a **Play** action. Show the story and current passage title. On the map, selecting a node highlights it. Enter or **Edit passage** opens its source. Returning to the map reveals the same node. Provide the same selection and opening actions from a keyboard-accessible passage list.
- In **Play**, distinguish **Play from beginning** from **Test from here · Signal Gate**, using the actual selected title. Launch the reviewed, current in-memory draft with the existing format-specific runtime and resource checks. A direct test starts a fresh run at the selected passage. Show where it started and provide **Back to passage** to restore source position, focus and unsaved edits. If Play is unavailable, state the specific missing requirement beside the action.
- Route both entry points through the existing Novelist draft and player operations. Preserve explicit exports, recovery, reimport conflict checks and package authorization. Distinguish draft recovery, changes in memory and a written story file in status text. Reuse the existing map behavior for unresolved or computed destinations.

### Bracken Pier desktop acceptance

1. In a scratch project on an isolated display, open [The Signal at Bracken Pier](../crates/qt-novel/tests/fixtures/harlowe-roundtrip.twee) through Write. Leave the side inspector closed. Capture the whole window showing the central views, select **Signal Gate** on the map, then open **Passage source**. Repeat the selection and navigation by keyboard.
2. In the unsaved source change `_threshold to 2` to `_threshold to 3` and replace the sign's revealed sentence with “The last ferry leaves at midnight.” Switch to the map and back. Verify the selected passage, edits, caret and undo history survive.
3. Choose **Play → Test from here · Signal Gate**. Verify the first passage is Signal Gate, the lantern hook is empty and signals are 0. Choose **Read the sign** and observe the new sentence. **Signal again** returns to Signal Gate at 1. This proves the selected entry point and the edited draft were used.
4. Start a fresh **Play from beginning**. At Quay, take the lantern. At Signal Gate confirm **Unlock** is absent after two signals and appears after three. Follow it and check the ferry ending. This second route exercises the edited condition with the story's normal startup and choice history.
5. Return to Signal Gate with **Back to passage**. Check typing focus and the edited source. Compare the scratch input with the original fixture before export. Capture the map selection, central editor and direct test result, and record build, format, display and observed results. Run a SugarCube 2 stateful passage-map/play smoke and confirm an ordinary Markdown draft still opens, edits and retains undo. Keep this milestone open until the actual desktop path passes.

**Runtime baseline.** QT's Harlowe 3.3.9 player HTML was exercised with both edits in memory in an isolated Chrome session. Direct entry at Signal Gate showed an empty lantern hook and 0 signals. Reading the sign revealed “The last ferry leaves at midnight.” Signalling once showed 1. In a fresh run from Quay, taking the lantern kept Unlock hidden through 2 signals and made it available at 3. Unlock displayed “The ferry answers with one short bell.” Both routes ran without Harlowe errors and the original fixture and scratch input remained byte-identical. This check covers the player and story logic. The central map, editing, focus and return path require the desktop check above.

**Central desktop verification.** In an independent isolated Linux Write session, selecting Signal Gate on the map and choosing **Edit passage** opened its central source. After editing both lines, **Play → Test from here · Signal Gate → Read the sign** displayed the edited sentence. A fresh run from Quay with the lantern hid Unlock at 2 and offered it at 3. **Back to passage** returned to the edited source. The scratch input still matched the original fixture byte for byte. [Direct test screenshot](workspace-examples/novelist-central-signal-gate-test.png)

## N13b · Make the tools findable and the language familiar

In Compose, open **Navigator → Narrative → Twine · Passage map**. From any local project, press **Ctrl K**, search for [node editor](workspace-examples/novelist-central/discovery-palette.png), then select **Twine · Passage map**. Open a listed story and choose [Passage map](workspace-examples/novelist-central/discovery-map.png). Select a passage and choose **Edit passage** or press Enter. If writing tools are inactive, **Twine · Add writing tools…** opens the package review. No activation happens on that click.

On a private Linux display, `sdk/check-twine-discovery.py` verified discovery from Develop with Novelist inactive and then active. The active searches covered Harlowe, SugarCube, branching story, passage map and node editor. Opening Bracken Pier showed the Quay and Signal Gate nodes. The input file stayed byte-identical and no novel.json appeared. This is a scripted discovery check. The independent first-time writer exercise remains open.

Use these proposed labels at the point of use. Preserve Twine's passage, choice and format names so authors can move between QT and Twine.

| Where the writer is | Writer-facing wording | Interaction |
| --- | --- | --- |
| Starting in Write | **Open story…**, **New branching story…** | Offer project story files and show the supported format/version where the author chooses a file or format. Explain how to enable Novelist when needed. |
| Opening the navigator | **Branching story** | Surface the story and its passage map together. Keep manuscript scenes and Twine passages distinguishable. |
| Building a route | **New passage**, **Add choice…**, **Starting passage** | Ask for the choice text and destination passage. Use the passage title wherever an action depends on selection. |
| Checking a route | **Play from beginning**, **Test from here**, **Back to passage** | Explain that a direct test skips earlier choices. Put runtime or file details next to the action that needs them. |
| Moving work to Twine | **Export Twee source…**, **Export playable HTML…**, **Review changes from Twine…** | Name the resulting file or review step. Keep existing commands searchable under their familiar names. |

Use the same labels in menus, shortcuts, accessible names, empty states and help. Verify a first-time writer can open a supplied story, find a named passage, add a choice and explain the two play actions using the visible controls. Record any labels that required prompting, revise them, and repeat the task.

Keep the window breadcrumb and companion context accurate when switching between Markdown and a branching story. With Breakwater open, switch to Signal Gate and check that the active document is identifiable as Bracken Pier. If the companion remains pinned to Breakwater, label that pin explicitly. Any review should name its actual source before sending.

## N13c · Resume the manuscript and write

Reuse the Write navigator, existing writer page and per-project layout. For a returning writer restore the last available scene or passage and its position. For a first visit show the manuscript title and an actionable scene list. For an empty project offer **Open draft…** and **Write first scene**. Basic Markdown writing continues to work without creating a manuscript. Open a scene by its title or Enter, and place metadata and reordering in secondary actions. Give the central draft the available space, use one document heading and show save or recovery status close to it. Verify restart, a moved or missing last file, keyboard navigation and a custom layout.

## N13d · Review a passage and return to writing

Offer **Review passage…** from the selected text and keyboard. Open the assistant with the source title, exact excerpt and an editable request before sending. Respect the writer's pinned panel preference. Closing the review returns focus to the same text. Use existing style and continuity review where available. Verify a Unicode selection, an unsaved edit, cancellation and a completed review on a real draft. Check the whole flow in a narrow window and at increased text size.

### N13a desktop evidence

Linux Xvfb at 1320 × 880 and 1× display scale, Vulkan, Chrome 159.0.8154.112. The optimized desktop and CLI were built with `CARGO_PROFILE_RELEASE_LTO=false CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16 cargo build --locked --release -j5 -p qt-app -p qt-cli --features qt-app/editor-load-probe`. The desktop binary for these captures had SHA-256 `271769ca4426c57bd000c71fd893f2498ebd5315e581955d2212521b379ffa1c`. A fresh private agent home activated the bundled Novelist package with graph, layout and manuscript grants. No manuscript manifest was created.

- Opened Breakwater, chose Compose, then Navigator → Narrative → Twine. Opened Bracken Pier from the project. Selected [Signal Gate on the map](workspace-examples/novelist-central/gate-map.png), pressed Enter and replaced its body with the [two intended changes](workspace-examples/novelist-central/gate-editor.png). Alt+M, Up, Down and Enter returned to that source. A character typed after the second scalar landed at the expected offset. Undo and copying the full body reproduced the edited passage exactly.
- Chose Play and reviewed the current Harlowe 3.3.9 draft. [Test from here](workspace-examples/novelist-central/gate-test0.png) began at Gate with the lantern hook empty and zero signals. Read the sign revealed [the midnight sentence](workspace-examples/novelist-central/gate-sign.png). Signal again returned to Gate at [one signal](workspace-examples/novelist-central/gate-test1.png).
- Play from beginning opened [Quay](workspace-examples/novelist-central/gate-quay.png). After Take the lantern, Unlock was absent [at two](workspace-examples/novelist-central/gate-two.png) and present [at three](workspace-examples/novelist-central/gate-three.png). Unlock reached [the short bell ending](workspace-examples/novelist-central/gate-ending.png). Back to passage restored Gate and typing at the same caret. Undo and clipboard comparison again matched the edited passage. Ctrl K → Twine and the Manuscript launch button focused the same tab. Throughout, the project Twee and Markdown files matched the original fixtures. The earlier screenshots show the Markdown breadcrumb that prompted the separate N13b correction.
- A fresh SugarCube 2.37.3 project opened [The Lantern Gate map](workspace-examples/novelist-central/sugar-map.png). Play → Search the wreck showed the key and one coin. Circle the harbour gave [two coins and Unlock](workspace-examples/novelist-central/sugar-two.png). Unlock reached [Open](workspace-examples/novelist-central/sugar-ending.png). The separate [writer page check](../sdk/check-writer-page.py) passed with the same executable.

### N13b desktop check

Press **Ctrl K** and choose **Twine · Passage map**. If Novelist is inactive, choose **Twine · Add writing tools…** and review the package first. The Navigator offers the same shortcut. **Inspect** reads the title and declared format without opening or playing the story. Opening an inspected path checks that the source is still the same. **New branching story** lets you choose a [file, title and format](workspace-examples/novelist-central/new-story.png). Choose Harlowe 3.3.9 or SugarCube 2.37.3. The [central editor opens Start](workspace-examples/novelist-central/sugar-start.png). Use **Passage map** to work with nodes.

On isolated Linux, `sdk/check-twine-creation.py` passed with both `--format Harlowe` and `--format SugarCube`. Each run inspected Bracken Pier and created a different story with one Start passage, a version 4 IFID, and the selected format and version. The original story and plain draft stayed byte-identical. Neither novel.json nor an agent request was created. `sdk/check-twine-discovery.py` also passed with and without `--evidence`.

In a second isolated project the [opening view](workspace-examples/novelist-central/opening.png) offered both project Twee files. Selecting story.twee and then Signal Gate in the [central map](workspace-examples/novelist-central/central-map.png) showed The Signal at Bracken Pier / Signal Gate in both the breadcrumb and Companion. Add choice with destination Closed and choice text “walk home” added a fourth link, [visible in passage source](workspace-examples/novelist-central/added.png). Selecting the [Markdown tab](workspace-examples/novelist-central/returned-page.png) restored Breakwater in the header and Companion. Ctrl K → Twine returned to the same draft. After replacing Gate with the two intended edits, the new [direct test](workspace-examples/novelist-central/current-test.png) again revealed the midnight sentence at zero. Neither project file changed. The chooser lists paths already known to Navigator and also accepts a project-relative path. The exact declared format appears on opening. This scripted check does not establish first-time writer usability.

### N13c restart checks

On isolated Linux X11, opened Bracken Pier from Narrative, selected Signal Gate on the map and pressed Enter. Replaced the body with the midnight sign and three-signal guard, selected `t:` and moved the original file. A fresh process in the same private profile [warned that the source was unavailable](workspace-examples/novelist-central/missing.png). **Recover draft** [restored Signal Gate](workspace-examples/novelist-central/resume.png). Copy returned `t:` and Select All / Copy matched the complete edited passage. Changing only the selection to `set` and restarting again restored that exact selection. The moved original retained its bytes and no manuscript index appeared. Recovery still requires an explicit choice. This test exercised process termination after the checkpoint, not a kill during a write.

The six Twine recovery tests cover a backwards Unicode range over working text, out-of-bounds offsets, a record without selection, project isolation and explicit discard.

On the same isolated 1320 × 880 display, Compose [offered three starting points](workspace-examples/novelist-central/empty.png) in a project without drafts. **Open draft…** opened an existing Breakwater Markdown draft in a separate run without creating `novel.json`. Renaming the clean file outside QT, then restarting, [showed the original name and the relocated draft](workspace-examples/novelist-central/relocated.png). QT leaves the choice to the writer. It does not guess a new manuscript binding.

**Write first scene** created Lantern with Enter. **New scene** in Navigator added Signal with the Create scene button. Used Tab and Enter from the filtered outline to [return to Lantern](workspace-examples/novelist-central/titles.png). Selected the package’s custom Novelist layout, opened Manuscript, selected `rac` in `Bracken` and restarted. The layout reopened on Lantern. Ctrl K → Focus editor [showed the restored selection](workspace-examples/novelist-central/custom.png), and Copy returned exactly `rac`. The startup surface does not claim typing focus automatically. The plain Markdown check used `python3 sdk/check-writer-page.py target/redesign/qt-x target/n13c/plain` and covered page/source switching, formatting, undo, redo and autosave.

In the final optimized build, the project breadcrumb’s [Overview](workspace-examples/novelist-central/overview.png) showed Signal as the resume target and both scenes in manuscript order, with other drafts separate. Clicking Lantern returned to its focused editor in one action. Scene tabs use titles in Write, with the file path on hover and a path qualifier for duplicate names.

### N13d passage review

Select text on the manuscript page and choose **Review passage…** in the formatting bar or Companion context. Ctrl Shift M (Command Shift M on macOS) opens the same review. The floating review leaves the dock layout and Companion tab alone. Edit the question, check **Preview request** and choose **Send for review**. The source title identifies the draft locally. The request includes the instruction and selected passage. Page mode uses visible prose, while Markdown mode uses the exact selected source. The current conversation and its history still apply. The author explicitly chooses Fiction in ordinary projects. Managed manuscripts retain their restricted profile.

An approved, current Writer Style can be included by choice. The host checks the profile again before sending. The request asks about clarity, voice or continuity by default. No notebook, route or continuity evidence is automatically attached. Use Prepare story context for evidence-based work. A reply is a margin note and never replaces manuscript text.

**Linux desktop verification.** Optimized Vulkan build with the editor probe, SHA-256 `9be49c720af64de2ef98633d698ddeb2d50a84a1c4f31d6058f2bc281bfab5a0`. Run from the repository root with a private Xvfb display and a loopback OpenAI-compatible fixture created by the script.

```sh
python3 sdk/check-passage-review.py target/redesign/qt-ab target/n13d/gate
python3 sdk/check-writer-page.py target/redesign/qt-ab target/n13d/plain
```

- Used Breakwater with a temporary first line containing a link, bold text and Unicode. Disabled autosave and inserted an unsaved x. At 120% reading size, [opened by keyboard](workspace-examples/passage-review/keyboard.png), cancelled with zero requests and copied [the same selection](workspace-examples/passage-review/selection.png).
- At 980 × 720 reopened from the toolbar, changed the question to “voice”, explicitly chose Fiction and [previewed the request](workspace-examples/passage-review/preview.png). The server received exactly one system and one user message, no tools, no hidden link destination and no adjacent prose. The selected text was exactly “xZoë à l’aube”. Inspected the [returned note](workspace-examples/passage-review/answer.png). Return to writing restored the same selection for Copy.
- Editing while a second review was open [removed Send](workspace-examples/passage-review/stale.png). Disk bytes stayed unchanged and no manuscript index appeared. The separate writer-page check passed formatting, source switching, selection, undo, redo and autosave. The script tests the plain-draft path without a registered workbench. It uses a scripted local reply. Production models and other operating systems were outside this check.

A second isolated run on the same build activated Novelist with graph, layout and manuscript grants and seeded a private Writer Style profile with no source records. [Included revision 1](workspace-examples/passage-review/style.png), then advanced the profile to revision 2 before clicking Send. QT [removed the stale guidance](workspace-examples/passage-review/drift.png) and the endpoint recorded zero requests. After cancellation, reopening and opting in again, the server received exactly one request with revision 2, “Keep cadence.”, “Avoid clichés.” and “Zoë à l’aube”. No private profile name, hidden link destination, surrounding prose or tools appeared. The note returned to the same window. This tests revision changes and the approved projection. Source citation validation and profile creation have separate Writer Style checks.

### Windows source and edition access

The Windows source uses the same held-parent contract as Unix for Twine inputs, reviewed passage media and new single-file editions. Each [relative open](https://learn.microsoft.com/en-us/windows/win32/api/winternl/nf-winternl-ntcreatefile) starts at an open directory. QT refuses junctions and other reparse points below the drive or share root. A single filename cannot introduce a parent traversal or an alternate data stream.

QT writes an exclusive temporary file in the selected directory and flushes it before [renaming by handle without replacement](https://learn.microsoft.com/en-us/windows-hardware/drivers/ddi/ntifs/ns-ntifs-_file_rename_information). Windows blocks a second reader during the exclusive write. The completed edition inherits the destination's permissions. Choose a private destination for unreleased work. This guard covers file access during a single operation. Source revision and package checks still apply between review and publication.

On dell, the MSVC library tests and the SugarCube image, inventory and Harlowe targets passed 180 checks with four ignored. Two additional offline Chrome checks and the stock Bracken Pier import passed separately. The remaining ignored test requires LibreOffice. The linker warned about unavailable Microsoft runtime debug symbols. The test executables linked and ran. This run used the Windows test profile and a fresh build directory, independent of the desktop release build.

The substitution check renamed the folder after opening the source and output parents. It replaced the original path with a junction to a second folder containing a different file with the same name. Existing handles still read and published in the renamed folder. A new lookup through the junction failed. The test verified the other folder stayed intact, no second edition replaced the first and the directory contained no temporary files. The separate sharing probe observed Windows error 32 during staging and a successful read after close. Network-share behavior and observing an independent first-time author remain open.


### Compose at 200% zoom

In a narrow workspace, the [Manuscript tab](workspace-examples/writer-zoom-compose.png) contains the page. **Manuscript tools** opens the separate panel. Both labels remain distinct when the optional workbench is absent. Select a passage and use the bold button or Ctrl B, or Ctrl I for italics. F10 opens [Focus on that passage](workspace-examples/writer-zoom-focus.png). Return with F10 to continue on the full page.

On Linux b68335af, `python3 sdk/check-writer-zoom.py QT OUTPUT` verified the original Breakwater bytes after scrolling, formatting, editing in Focus, saving and undoing the changes in a 1320 × 880 private display. This uses app zoom on one monitor. It does not test mixed-DPI transfers.


## Desktop Save across platforms

The [same 18 tests](workspace-examples/keyboard-desktop-tests.json) passed against source snapshot `13d0adc33511` on Linux x64 and Windows x64 in the release profile and on macOS 26.6.2 arm64 in the test profile. The Windows linker reported LNK4099 for missing MSVC debug symbols. Both remote builds checked all 798 manifest inputs in separate build directories.

In a disposable project, the production desktop opened `chapter.md`. A single egui frame delivered `海 ` and Ctrl+S or Command+S. The test asserted that a write was pending before the next poll, let the desktop checkpoint writer finish, and read back `海 Tide.` with the original CRLF. A second same-frame edit and Save after an external write left the external bytes intact and the buffer dirty. No novel metadata appeared. Four Bevy event tests independently check modifier ordering, layout symbols, window transitions and printable AltGr input. The remaining cases cover Page, Focus and overlapping saves.

Run `cargo test --locked -p qt-app --bin qt -- shortcut_tests desktop_save_includes_same_frame_text files::page:: files::focus:: overlapping_saves_preserve --test-threads=1`. The tests exercise in-process input and storage. They do not certify physical keyboard delivery, native window interaction or audible screen reader output.

## AltGr, clipboard and Save

On Linux a Polish keyboard can report AltGr as an unidentified physical key. With Ctrl held, the prior desktop interpreted the physical V as Paste. On a private display it inserted the test clipboard value in a draft where the author typed `„`. The desktop now handles each key before deciding whether to access the clipboard. It uses the modifiers held at that point in the input sequence and keeps egui’s routing for focused contexts. Switching windows clears the previous window’s modifier state. IME processing remains with bevy_egui.

An additional failure occurred when Cut and Save arrived in one frame. The old Save command ran before the editor had applied the cut. QT now remembers the workspace and path at the shortcut, lets the editor apply the input, then requests the same guarded save. The test sends Cut and Save in a single X11 flush and checks the on-disk draft before autosave. It repeats the sequence with Paste and Save.

Linux `d3ef762433d7` passed the expanded `sdk/check-compose-altgr.py` check below. The saved text began with `æəłćź„` and then `æəłćź„æəłćź„`. The private clipboard still held its original sentinel. Copy transferred the selected text, Cut and Save left only CRLF, and Paste and Save restored the exact draft. No requests were sent and no novel metadata appeared. A Rust regression also covered a bracket on the physical 8 key and switching input to a second window. Native window checks remain open. The [in-process tests](#desktop-save-across-platforms) also ran on Windows and macOS.

The [same Linux binary](workspace-examples/writer-keyboard-routing.json) passed the narrow Picture and both table checks below, named link editing and composer history across restart. Native Wayland Focus kept the draft intact during preedit, cancelled without changing the page, committed once, saved, undid and returned to Compose. These runs used the research profile with debug information and incremental compilation disabled.

On the same binary, switching the X11 keyboard from Polish to US International produced `é` from dead acute plus e and `'` from dead acute plus space. The next character and immediate Save preserved the original draft and clipboard. In a separate private GNOME Wayland session, `sdk/check-wayland-composer.py` found **Message qt** by its accessible name, selected the first four characters and sent `check @notes.md` by keyboard. The loopback request included the file once and the source stayed unchanged.

## Fast Compose shortcuts

The Picture, Link and Footnote hints follow the platform's shortcut notation. The desktop now looks up the modifiers held when J and Tab were pressed. Previously, pressing and releasing the entire shortcut between frames could insert a stray j into the draft or move forward instead of back in a table. On X11 the Polish layout can report AltGr without a known physical key. QT tracks that modifier by its logical name and preserves the printable F, J and L characters when Ctrl is held as well.

Linux build `22be2eadce84` passed the original checks on private X11 displays. The Polish check has since gained clipboard coverage. The narrow picker searched 25 images, rejected an altered file, recovered and inserted the picture. The first line stayed at y = 222. Both table runs verified reverse navigation, editing, history and the underlying Markdown. The Polish run compared saved UTF-8 bytes including CRLF after `æəł` and then `æəłæəł`. Before the fix, Ctrl with AltGr and F opened Find. Other layouts, physical keyboards and cross-window transitions remain separate checks.

```sh
env -u DISPLAY -u WAYLAND_DISPLAY python3 sdk/check-insert-illustration.py QT OUT/picture --quick --narrow --search
env -u DISPLAY -u WAYLAND_DISPLAY python3 sdk/check-page-navigation.py QT OUT/styled --quick-tab --styled
env -u DISPLAY -u WAYLAND_DISPLAY python3 sdk/check-page-navigation.py QT OUT/blank --quick-tab --blank
env -u DISPLAY -u WAYLAND_DISPLAY python3 sdk/check-compose-altgr.py QT OUT/polish
```

## Native picture controls

The `picture_from_accessible_controls_preserves_source_and_history` test runs the production Compose toolbar and editor in a private egui context. It checks that Picture is accessible, opens it with Ctrl+Alt+J or Command+Option+J, enters `海 chart` and activates `art/Sea chart (2).png` and **Insert picture** through enabled AccessKit actions. It waits for the scoped preview, checks the exact formatted CRLF draft, caption selection and multiline editor focus, undoes and redoes the insertion and verifies the original on-disk bytes. This exercises egui input directly. Physical keyboard dispatch, screen reader speech and native window interaction require separate verification.

[Native results and input hashes](workspace-examples/writer-native-picture.json) cover snapshot `2812c6fff92c`, before the keyboard routing and Save changes. All twelve Page and Focus tests passed on each platform. Windows x64 ran six file-access tests and 206 Novelist tests, with three ignored. macOS 26.6.2 on Apple silicon ran eight file-access tests and 208 Novelist tests, with three ignored. Linux ran the locked workspace suite with 1,761 passes and 41 ignored. The two native builds verified 798 inputs each.

The Dell release-mode test executable ran in an isolated session. The log connection closed before completion. QT retrieved the test results from the machine. The interrupted restore left 1,963 files in the temporary source directory. Recovery held the build lock, refused to overwrite existing files, and verified all 3,792 restored paths and SHA-256 hashes against the original release archive. No installer or shared release changed.

## Add a picture in Compose

Place the cursor in a paragraph or on an empty line. Choose **Picture** beside Link, or press **Ctrl Alt J** on Linux. Describe the picture in plain text and select a local PNG or JPEG. The [picture picker](workspace-examples/compose-add-picture.png) shows a preview. Choose **Insert picture** to add the reference on its own line after the paragraph or at the empty line. Existing prose stays intact. The description is selected for editing. Press **Ctrl Enter** to reopen the picture and choose **Show on page** to keep the snapshot visible.

The picker looks in the saved draft’s folder and its subfolders. It follows project ignore rules and omits hidden, private and symlink paths. It lists up to 10,000 matching filenames. For more than six results, type part of the filename in the search box. The image stays where it is, so keep its relative path intact when moving the draft. No package or manuscript setup is required.

The preview and final file check run off the UI thread. A [changed picture](workspace-examples/compose-picture-changed.png) must be selected again. Moving the selection, changing projects or editing the draft invalidates the pending insertion. Compose checks that the image forms a standalone paragraph and preserves the other blocks. Use an ordinary paragraph outside tables, quotes, lists and code blocks. The description must be a single line without Markdown formatting. Preview limits are the same as for existing illustrations.

Linux research build `e4a85954a20b` passed both isolated PNG runs below. The tests cancelled the toolbar action, opened the command by keyboard, checked actual preview pixels, replaced the selected file, verified refusal, restored it and selected it again. The longer list used Tab and a search for “pier” among 25 pictures. Both runs saved exact CRLF bytes, opened the inserted image, closed the preview, undid the insertion in one step and redid it. The asset remained intact. No assistant request or novel metadata appeared. An earlier build missed Undo twice after closing the preview. Compose now restores editor focus once the modal has closed.

```sh
env -u DISPLAY -u WAYLAND_DISPLAY python3 sdk/check-insert-illustration.py QT OUT
env -u DISPLAY -u WAYLAND_DISPLAY python3 sdk/check-insert-illustration.py QT OUT-SEARCH --search --narrow
```

Repeating the first command with `--jpeg` also passed insertion, changed-file refusal, preview, exact save, Undo and Redo.

The initial toolbar wrapped Quote to a second row and shifted the page by 32 pixels when the image controls took its place. Clicking the line after an existing image then selected the wrong text. The revised toolbar uses tighter spacing at the normal width and a deliberate row break in narrow panes. The first line stayed at y = 198 in the 1320 px window and y = 222 at 940 px. The existing wrapped-picture test again selected the correct lines above and below the image. The first narrow probe looked for pixels outside the preview. The corrected probe samples the centre of the resized window.

Rust tests cover changed revisions and selections, nested drafts, symlinks, ignored and private paths, Unicode before the caret, repeated descriptions, blank lines and rejection inside protected blocks. The UI checks used private Linux displays. Native desktop interaction remains open.

## Show an illustration on the page

In Compose, place the caret in an image description. Choose **View image** or press Ctrl Enter. For a [standalone local illustration](workspace-examples/compose-local-illustration.png), **Show on page** places the picture above the editable description. Use **Hide image** or Ctrl Enter on that description to return to text alone. Only one picture is shown in the draft at a time.

The picture is a snapshot. If the original changes, hide and reopen it to read the new file. Editing the draft or switching to Markdown clears the snapshot. Its text stays selectable, and the picture adds no characters to the draft. The file remains ordinary Markdown.

Use a line such as `![Harbour lights](art/pier.png)` with no other content. The full page supports simple local PNG and JPEG references up to 2 MiB and 16 megapixels. The preview applies [JPEG orientation](workspace-examples/compose-photo-orientation.png). Images embedded within a sentence or including a title can still use the dialog for supported references. There is no automatic image fetch.

For a filename containing spaces, Compose recognises a Markdown reference such as `![Harbour lights](<art/Harbour lights (draft).png>)`. The preview uses the literal filename relative to the draft. Keep the angle brackets in the file. The caption remains editable on the page. Encoded substitutions in image paths stay unsupported.

The previous Linux build offered no preview for the example. Build `95d9aabf856e` displayed the [wrapped description and local picture](workspace-examples/compose-named-illustration.png). The 64 × 32 PNG and EXIF-rotated 32 × 64 JPEG appeared at the expected dimensions. Selecting text above and below the picture, revising the caption, saving and undoing preserved the surrounding text and exact original reference. A pinned snapshot survived removal of its source. After hiding it, reopening showed “Image unavailable” until the file returned. The dialog check also refused a symlink pointing outside the project. No assistant request or manuscript setup was needed.

Run `env -u DISPLAY -u WAYLAND_DISPLAY python3 sdk/check-page-illustration.py QT OUT CLI --named-asset` for the dialog. Repeat with `--inline --wrapped` for the PNG and `--inline --jpeg` for orientation, using a fresh output directory for each. The toolbar check locates **View image** by its label after the earlier fixed coordinate missed the control.

## Editing a heading with closing hashes

In Compose, a heading such as `## Café tide ##` displays and copies as
`Café tide`. Markdown keeps the authored ending, including a different
number of closing hashes and any trailing tabs. Only the final separating
space or tab belongs to the closing run. A writer can therefore type a space,
pause, then carry on with the next word. Enter moves to the next line after
the closing run. Changing level preserves it and Paragraph removes it.
Attached hashes such as `C#` stay visible.

Run the [isolated check](../sdk/check-heading-closing.py) on Linux with
`env -u DISPLAY -u WAYLAND_DISPLAY python3 sdk/check-heading-closing.py "$QT" target/heading-check`.
It uses an ordinary draft with Windows line endings and compares saved bytes
after editing and undo. The check never opens the user's own project.

## Changing the style of one word

Select a word inside a longer bold or italic phrase and use the toolbar or
Ctrl+B / Ctrl+I. For example, removing bold from “tide” in **Café tide harbor**
leaves **Café** tide **harbor**. The writer can continue typing over the same
selection. Spaces at a split stay outside the Markdown delimiters.

Earlier Linux build `82d0d41ec7ce` removed bold from both words when the
writer selected just “bright” in **bright harbor**. On `f45d257ab7db`,
[the desktop check](../sdk/check-partial-emphasis.py) preserved bold on
“harbor”. In [Focus](workspace-examples/writer-partial-emphasis.png) the middle
word remained selected after the split, and save, undo and redo preserved the
original line endings.

The editor reparses a proposed change before applying it. The words, other
styles and their boundaries must still match. A caret alone does not remove
formatting. For ambiguous selections across separate runs, choose a smaller
selection. For a style that continues beyond the focused passage, return to
the full document.

The same desktop test [clicked Italic on “quiet”](workspace-examples/writer-link-italic.png)
inside a bold link. The other word stayed italic. Typing over “quiet” left
the link destination and surrounding bold text intact. Two undos restored
the exact original draft, including CRLF line endings.

Run with `env -u DISPLAY -u WAYLAND_DISPLAY python3 sdk/check-partial-emphasis.py "$QT" target/emphasis-check`.

## Composing text in Focus

On Linux `f45d257ab7db`, a private Sway session opened an ordinary Markdown
draft, selected the bold words “tide 海” and entered Focus with F10.
The [preedit](workspace-examples/writer-focus-preedit.png) appeared below the
selection. AT-SPI reported the six selected characters unchanged. Cancellation
restored the sampled area exactly. The next composition committed 日本 once
inside the existing bold span. The surrounding Unicode prose, link and Windows
line endings survived a byte comparison after saving.

Undo restored the selected range 0–6 with the caret at 6. Escape returned to
Compose with the original document selection 14–20. The [measurements](workspace-examples/writer-focus-ime.json)
come from a private input-method-v2 test client. The accessibility bridge
logged signature warnings, but text, caret and selection queries succeeded.
This does not establish physical candidate placement or platform keyboard support.

With Sway, Grim, Xvfb, system Python with AT-SPI, and the [Wayland test dependencies](workspace-engine-e0.md#e553-wayland-composition)
on the test host, run the following from the repository root.

```sh
xml=$(find "${CARGO_HOME:-$HOME/.cargo}/registry/src" -path '*/wayland-protocols-misc-0.3.12/protocols/input-method-unstable-v2.xml' -print -quit)
env -u DISPLAY -u WAYLAND_DISPLAY /usr/bin/python3 sdk/check-focus-ime.py "$QT" "$xml" target/focus-ime-check
```

## Keeping the caret with the prose

In Compose, typing a heading prefix at the beginning of a line hides the Markdown characters. The caret now stays before the first word. If you paste a Markdown link, typing continues just after the displayed label. Deleting the separator between matching bold or italic runs joins the words in one run. The editor checks the visible text, surviving styles, link destinations and titles before it accepts a join. It declines ambiguous joins.

On an existing table, a single-cell edit that would split columns or remove the table is refused. The original cell stays selected. Use Markdown for structural changes. You can still add a paragraph before a table, remove a whole table or navigate and edit an empty cell.

### Isolated desktop checks

The [before run](workspace-examples/page-boundaries/before.json) used Linux build `f45d257ab7db`. Starting with “one”, entering the heading prefix and typing X saved `# onXe`. Removing the space in `**one** **two**` saved `**one****two**`. Redo reproduced both mistakes. The [first correction](workspace-examples/page-boundaries/newline-before.json) on `bf3cc44039c3` still refused to join two runs separated by a Windows line ending.

The [updated run](workspace-examples/page-boundaries/after.json) used Linux build `08df554319f0`. It saved [the heading](workspace-examples/page-boundaries/prefix-typed.png) as `# Xone`, [the joined words](workspace-examples/page-boundaries/separator-deleted.png) as `**onetwo**` and [the link and following text](workspace-examples/page-boundaries/link-typed.png) as `[海](notes.md)Xone`. Backspace at the start of the second bold line [joined the two runs](workspace-examples/page-boundaries/newline-deleted.png). Undo and Redo restored the expected file bytes, including Unicode and CRLF. No manuscript metadata was created. The earlier table test changed the file on a pipe keystroke. The updated test kept [the cell selected](workspace-examples/page-boundaries/table-guard.png) and checked the original file before continuing with navigation and a normal edit.

Run from the repository root with a fresh output directory and the Linux desktop binary in `QT`.

```sh
env -u DISPLAY -u WAYLAND_DISPLAY python3 sdk/check-page-boundaries.py "$QT" "$OUT/boundaries"
env -u DISPLAY -u WAYLAND_DISPLAY python3 sdk/check-page-navigation.py "$QT" "$OUT/table"
env -u DISPLAY -u WAYLAND_DISPLAY python3 sdk/check-page-navigation.py "$QT" "$OUT/styled" --styled
env -u DISPLAY -u WAYLAND_DISPLAY python3 sdk/check-page-navigation.py "$QT" "$OUT/blank" --blank
```

These changes followed the Windows build `95dadd3a`. The Windows receipts for that build cover the earlier source.

## Joining quoted lines and list items

Compose displays a vertical rule or bullet where Markdown stores a quote
marker or list delimiter. Deleting only the line break before that marker
used to save `> First> Second` or `- First+ Second`. The
[original desktop check](workspace-examples/container-boundaries/before.json)
captured both changes on a disposable draft. The later selection and undo
checks in that run used the already damaged line.

A projected marker in the surviving suffix must still map to the same kind
of marker in the revised page. If joining the lines would turn it into
literal punctuation, the edit is refused. To join the prose deliberately,
select the line break, marker and following space and type a space. The
author can also edit raw Markdown. Literal bullets remain editable.

The [updated Linux probe](workspace-examples/container-boundaries/probe.json)
kept the source intact on Delete, copied the exact intended selection,
joined both examples and verified undo and redo against the original CRLF
bytes. Neither draft acquired manuscript metadata. The Rust regression
also covers a nested bullet, newline replacement with a space and a literal
bullet. Run the following on an isolated Linux host.

```sh
env -u DISPLAY -u WAYLAND_DISPLAY python3 sdk/check-page-boundaries.py \
  "$binary" "$out" --scenario quote --scenario list
```

Production Linux `29e7c32685ac` passed [all 31 checks](workspace-examples/container-boundaries/product.json)
when run without the scenario filters. The other cases exercised a heading
prefix, a Unicode link and the space and newline between bold phrases.

### Formatting across a line break

An author can select a phrase on adjacent lines of the same paragraph
and use Bold or Italic in Compose or Focus. For example, applying Italic
to the two bold lines below keeps the existing bold style.

```markdown
**Café
海**
```

Page checks the original paragraph before adding the delimiters. It keeps
the author's line endings and wraps a fully selected link with its
destination and title intact when the selection extends beyond the link.
It checks the resulting text and style ranges after parsing. Separate
paragraphs and separate list items remain protected. Crossing a link
boundary has [its own formatting rules](#formatting-part-of-a-link-with-surrounding-prose). The same control can remove the added formatting.

**Linux desktop check.** In the extracted package `888a9b3d20dd`,
[the original selection](workspace-examples/writer-soft-lines/before.png)
copied correctly, but clicking Italic left the file unchanged. In
`c57ca241c2e8`, the [Compose toolbar](workspace-examples/writer-soft-lines/compose-italic.png)
and [Focus shortcut](workspace-examples/writer-soft-lines/focus-italic.png)
both added the third asterisk at each end. The private X11 check verified
the exact UTF-8 bytes through Save, Undo and Redo. Focus opens with its own
caret, so the check selected the passage with Ctrl+A after F10. It cleared
the private clipboard before every copy to avoid accepting stale text.

Bold left [two separate paragraphs](workspace-examples/writer-soft-lines/separate-paragraphs.png)
unchanged. A backwards selection ending in [the link to port](workspace-examples/writer-soft-lines/linked-ending.png)
retained `harbor.md` and the title “Tide” inside the new bold span. Undo
restored the original bytes. The ordinary Markdown project acquired no
novel.json.

```sh
env -u DISPLAY -u WAYLAND_DISPLAY python3 sdk/check-partial-emphasis.py "$QT" target/soft-lines --soft-lines
```

The [test receipt](workspace-examples/writer-soft-lines/receipt.json) also
covers the original partial-emphasis check, bullet and quotation toggles,
and the multi-paragraph quotation check. On dell, the MSVC Novelist library
and selected Twine tests passed 201 checks with four ignored, including
both new emphasis tests among the passes. This used the frozen Windows
source archive plus four hash-checked Page files. The linker reported
missing CRT debugging symbols (LNK4099). No Windows desktop session or
installer was exercised by this run.

### Formatting part of a link with surrounding prose

Select “Café blue” in “Café blue sea today”, where “blue sea” links to
a document. Bold should style “Café” and “blue” together. “sea” should
still follow the same link without becoming bold. In Markdown the change
looks like this.

```markdown
**Café** [**blue** sea](harbor.md "Tide") today
```

Page places separate pairs of delimiters on either side of a link boundary.
The toolbar treats the pieces as one selection. A second toggle removes
the matching style from each piece. The host applies the entire source
change as one history step. Focus uses the same formatting operation on
the underlying document, including when only part of the label is visible.

A selection can start in one link and end in another. A mixed selection
that would remove a style from just one side, an image caption crossing
into prose and a selection crossing separate paragraphs stay unchanged.
The separate runs leave inter-word whitespace outside the delimiters.

```sh
env -u DISPLAY -u WAYLAND_DISPLAY python3 sdk/check-partial-emphasis.py "$QT" target/link-selection --partial-link
```

The [earlier desktop](workspace-examples/writer-link-selection/before.png)
left the selection unchanged. On isolated Linux `096180f92d6c`, clicking
[Bold in Compose](workspace-examples/writer-link-selection/compose-bold.png)
styled both pieces. One undo and redo restored the exact two versions,
and Ctrl+B restored the original. In [Focus](workspace-examples/writer-link-selection/focus-italic.png)
Ctrl+I formatted “sea today”, keeping the original link title, UTF-8 and
CRLF. Clipboard checks read the visible selection from a cleared clipboard.

The first working build counted [three words](workspace-examples/writer-link-selection/old-count.png)
in the two-word selection because it included the title. Page and Focus
now count their projected prose. The same document showed
[four visible words](workspace-examples/writer-link-selection/page-count.png),
[five in the Markdown source](workspace-examples/writer-link-selection/markdown-count.png)
and two in Focus. The test reads the full count label after a tighter
crop initially mistook the next letter for a digit. The [daily progress counter](#daily-manuscript-progress) uses the same
visible text as Page across all registered scenes.

The [receipt](workspace-examples/writer-link-selection/receipt.json) includes
the Linux package and native Windows MSVC library results. The Windows
job checked link formatting before the desktop counter change. It did
not exercise the Windows UI. The CRT debugging-symbol warning LNK4099
remains.

### Daily manuscript progress

**Today** shows the change in the visible words of all scenes since the
first saved manuscript read on the local calendar day. Open scene buffers
override their saved counts, including before autosave. Editing a link title
or destination no longer adds words to the target. The count beside Today
is for the current document, so it can still show the raw word count while
the author is editing Markdown source. Files outside the manuscript do not
contribute to the daily total.

QT records the daily baseline at `.qt/prose-words-YYYY-MM-DD.txt`. On
the first read after upgrading, it carries forward the difference between
the saved source total and that day's existing `.qt/words-YYYY-MM-DD.txt`.
The older file stays untouched. If a large amount of hidden text contributed
to the old total, the effective baseline can be negative. The original
wording at the start of the day cannot be reconstructed from a single
number. Later reads use only the new baseline. A malformed baseline makes
progress unavailable until repaired, preserving the original file.

The desktop checks the active Novelist grant and reloads the current book
under the book lock before counting saved scenes. The counter keeps the
existing word definition of whitespace-separated groups containing at
least one letter or number. It does not segment languages without spaces.

**Desktop verification.** The [original desktop](workspace-examples/writer-progress/before.png)
credited a hidden word. On Linux `7977a5b06a7c`, the author turned off
autosave in the private project, edited the [hidden title](workspace-examples/writer-progress/title.png),
saved it, then [added “dawn”](workspace-examples/writer-progress/prose.png)
and saved again. The check read the saved bytes before each Save and after
[reopening the upgraded project](workspace-examples/writer-progress/restart.png).
The [raw totals and baseline values](workspace-examples/writer-progress/receipt.json)
cover a fresh day and an upgrade.

| Run | Start | Title unsaved | Title saved | Prose unsaved | Prose saved | Restart |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Previous package | 0 | 1 | 1 | 2 | 2 | 2 |
| Fresh day | 0 | 0 | 0 | 1 | 1 | 1 |
| Existing day | 2 | 2 | 2 | 3 | 3 | 3 |

Run from the repository with the extracted desktop and CLI.

```sh
env -u DISPLAY -u WAYLAND_DISPLAY python3 sdk/check-writer-progress.py "$QT" target/daily-new "$CLI"
env -u DISPLAY -u WAYLAND_DISPLAY python3 sdk/check-writer-progress.py "$QT" target/daily-old "$CLI" --legacy
```

On dell, the MSVC library and daily progress targets passed 179 tests,
including both new progress checks. Three library tests were ignored.
The six source hashes and target results are in the desktop receipt.
The Windows run covered the domain code. The visible footer and restart
checks ran on Linux.

### Typing a bulleted list

In Page, press Enter at the end of a bullet to keep writing the list. Press Enter on an empty top-level bullet to start a paragraph outside it. The file keeps its original bullet character and padding, including when the previous line ends in a formatted link. Typing and the preceding Enter are separate undo steps.

The shortcut applies to simple Markdown list items with one to four spaces after the marker in drafts up to 256 KiB. Literal bullets, task markers, code, modified Return, paste and mixed input events keep their normal text editing behavior. The command checks the projected result before replacing Markdown.

Linux release build `88ffaba324c1` passed `env -u DISPLAY -u WAYLAND_DISPLAY python3 sdk/check-page-boundaries.py "$QT" target/list-return --scenario list_link_enter --scenario list_blank_enter` on two disposable CRLF drafts. The [new bullet](workspace-examples/writer-list-return/list_link_enter-typed.png) kept the hidden notes.md destination and the plus marker. The [paragraph](workspace-examples/writer-list-return/list_blank_enter-typed.png) followed a blank line after exiting the asterisk list. [Twelve checks](workspace-examples/writer-list-return/result.json) covered exact saved text, undo and redo of each operation, and no manuscript metadata.

### Numbered and nested lists

Enter continues a numbered item using its delimiter and padding. For example, `9)` becomes `10)` and `009.` becomes `010.`. Existing items keep their authored numbers. Enter after a nested item keeps the indentation. Press Enter again on an empty final child to move up one level and continue the parent list.

The editor requires a simple list in the Markdown parse tree. Inserting a sibling before an item's children could move them to the wrong parent, so those cases keep ordinary text editing. Markdown allows at most nine digits for the number. The editor leaves Return unchanged when incrementing would exceed that limit.

Linux release build `febd24c775cc` passed `env -u DISPLAY -u WAYLAND_DISPLAY python3 sdk/check-page-boundaries.py "$QT" target/list-depth --scenario list_number --scenario list_nested --scenario list_lift --scenario list_link_enter --scenario list_blank_enter`. The [three Page views](workspace-examples/writer-list-return/numbered-nested.png) show the new item after a link, an indented sibling and a return to the numbered parent. The [30 checks](workspace-examples/writer-list-return/numbered-nested.json) include saved bytes after typing, undoing the character, undoing Return and redoing each step. None of the five plain Markdown drafts acquired manuscript metadata.

### Typing a quotation

Press Enter at the end of a quoted line on Page to continue the quotation. Press Enter again on its empty final line to return to ordinary prose. The new line inherits the original indentation and spacing after `>`. An empty line between the quotation and the next paragraph keeps the new prose outside the quotation in Markdown. Undo removes the typed text and the structural change in separate steps.

This applies to explicit quote lines shown with a vertical rule. A literal rule, code, nested containers and quotations with unmarked continuation lines retain ordinary editing. The shortcut requires a single caret, plain Enter and a document up to 256 KiB. The editor checks the visible result against a fresh Markdown projection before it changes the draft.

The [previous Linux build](workspace-examples/writer-quote-return/before.json) saved the next word without a quote marker and grouped it with the line break. In [the updated view](workspace-examples/writer-quote-return/continue.png), the caret remains in the quotation after a bold word and linked café. The [second Enter](workspace-examples/writer-quote-return/exit.png) returns to prose. Build `fd3b56ec9888` used the following isolated desktop check.

```sh
env -u DISPLAY -u WAYLAND_DISPLAY python3 sdk/check-page-boundaries.py "$QT" target/quote-return \
  --scenario quote_link_enter --scenario quote_blank_enter --scenario quote \
  --scenario list_lift --scenario list_link_enter
```

All [30 checks](workspace-examples/writer-quote-return/after.json) passed on Linux. Five plain drafts retained their CRLF bytes and remained free of manuscript metadata. The tests include an explicit quote join, lifting an empty nested bullet and continuing a linked list item.

### PDF publication in a project with punctuation

The publication check used an isolated Legacy Coast copy under `pdf temp # % café`. Linux desktop `fd3b56ec9888` produced Markdown, DOCX and EPUB, then timed out waiting for PDF. The standalone conversion also failed with LibreOffice status 134. The profile argument used the raw path as a URL.

Build `24aa6eac4f4c` uses an absolute file URL for each temporary profile. It checks for the PDF header and end marker before publishing. The [desktop receipt](workspace-examples/writer-pdf-paths.json) records all four outputs. LibreOffice 26.2.7.3 produced a one-page PDF. The extracted text retained the author, front matter and Return before Opening. All four formats excluded the private note. The harness verified the original project hashes and observed no model requests.

To reproduce, set `QT` and `CLI` to the local executables and `BOOK` to the Legacy Coast fixture. The harness works on a temporary copy.

```sh
mkdir -p 'target/pdf temp # % café'
env -u DISPLAY -u WAYLAND_DISPLAY TMPDIR="$PWD/target/pdf temp # % café" \
  python3 sdk/check-bible-publishing.py "$QT" target/pdf-check "$CLI" "$BOOK"
```

The full Linux Novelist run passed 441 tests including the seven normally ignored checks. It used Chrome, LibreOffice and the matching stock Twine Bracken Pier export with Restart story. An older export lacked that link and failed the source comparison. Windows GNU and both macOS targets compiled the library and tests. Native LibreOffice on those systems remains unverified.

### Splitting a list item or quotation

In Page, place the caret inside a list item or quotation and press Enter. The second half moves to a new item or quoted line. It keeps the original spacing, indentation and marker style. In a numbered list, QT increments the number. A [split inside bold text](workspace-examples/writer-split/numbered.png) keeps both halves bold. A complete link can sit on either side of the break. Typing at the new caret and pressing Enter are separate undo steps.

The editor closes and reopens emphasis around the inserted marker, keeping adjacent spaces outside the delimiters. It checks the new list parent, visible text and formatting ranges before accepting the split. This shortcut leaves a selection, code, link interiors, list prefixes, complex containers and documents over 256 KiB to the ordinary editor.

The [previous Linux build](workspace-examples/writer-split/before.json) missed 12 of 18 checks on three mid-line splits. Build `e462f0be67bf` passed [all 30 checks](workspace-examples/writer-split/after.json) across five CRLF drafts. The command used disposable projects on Xvfb.

```sh
env -u DISPLAY -u WAYLAND_DISPLAY python3 sdk/check-page-boundaries.py "$QT" target/split-check \
  --scenario list_split --scenario list_bold_split --scenario quote_split \
  --scenario list_lift --scenario quote_blank_enter
```

### Windows manuscript save reliability

The first MSVC run on dell failed while replacing `.qt/novelist/story-ledger.json`. Five of ten reruns of the four route ledger tests reported Windows error 5 on the same operation. The failure affected different tests, and the logs did not identify the process holding the file.

Novelist now holds the destination directory and the synced temporary file open for internal saves. A replacement that encounters an access, sharing or delete refusal gets up to six short retries, totalling 255 ms of requested sleep. If the lock persists, the previous file remains in place. Publishing a new edition still refuses an existing destination.

The [native results](workspace-examples/writer-split/native-results.json) check all 175 source, fixture and manifest hashes against the isolated Windows job. The x64 MSVC run passed 439 tests. It covered the new Page split and quote tests, protected joins, daily progress, the Harlowe stock export and five Chrome reader checks. The only filtered test was real PDF conversion because dell lacked LibreOffice. The Linux run included that conversion and passed 443 tests. The Windows linker reported missing CRT debug symbols (LNK4099).

Ten further runs of the same four route ledger tests passed all 40 cases. Another ten runs each exercised a real sharing lock released after 45 ms and a persistent lock. They checked successful retry, original bytes on refusal, temporary file cleanup and exclusive publication. This is native library and headless browser evidence. Interactive Windows editing and the distributed Windows binaries have separate qualification.

### Composition inside the editor

The [previous preedit](workspace-examples/native-reader-source-preedit.png) appeared to join the following line. QT now draws temporary input in a separate panel using the active theme and transforms the caret from screen coordinates to the editor layer. It wraps text to the available width, shifts the panel left near the right edge and uses the space above a low caret. The overlay may cover nearby prose until canceled or committed. Preedit still leaves document bytes and undo history alone.

[Formatted Page](workspace-examples/page-preedit-panel.png) used optimized Linux `e00670af6c4b`. The [source viewport](workspace-examples/source-preedit-panel.png) used `ef26a7f1bfc7` with the editor probe. On a private Sway display, both showed the Japanese candidate at an insertion point and over selected text. Both restored the original pixels after cancellation, showed the same candidate again, saved the committed text and restored the original source on undo. The harness compared AT-SPI text, caret and selection with the expected document throughout. Run the E5.53 input method command in [the engine notes](workspace-engine-e0.md) with `--formatted` on the standard build and `--viewport` on the probe. The right and bottom edges have geometry tests. Physical multi-display candidate placement is still open.

### Return before the first word

Press Enter immediately before the first word in a simple list item or quotation. The current marker stays on an empty line. The original text moves to a new line with its link or emphasis intact. The caret lands inside the formatting, so typing continues the linked or bold text. Numbered items increment and retain their delimiter. The [four Compose examples](workspace-examples/writer-split/start.png) show the typed x and the caret.

Markdown can treat an empty first child as text belonging to its parent. In that case QT inserts a blank line before the child and checks the parsed parent of both markers. A split still requires matching visible prose and formatting. Existing children, complex containers and positions inside a prefix remain outside the shortcut.

The [baseline](workspace-examples/writer-split/start-before.json) on Linux e00670af6c4b failed 16 of 24 checks on four CRLF drafts. Return put a newline inside the link opener or bold delimiters and dropped the continuation marker. Build 1e78f4f23739 passed [42 of 42](workspace-examples/writer-split/start-after.json) on isolated Xvfb. The seven drafts include three earlier mid-line cases. Each check set verifies typed source, two undo steps, two redo steps and absence of manuscript metadata.

```sh
env -u DISPLAY -u WAYLAND_DISPLAY python3 sdk/check-page-boundaries.py "$QT" target/start-check \
  --scenario list_start --scenario list_ordered_start --scenario quote_start \
  --scenario list_nested_start --scenario list_bold_split --scenario quote_split --scenario list_split
```

## Adding a footnote in Compose

Place the cursor after a word in an ordinary paragraph or select the words to annotate. Choose **Footnote** or press **Ctrl Alt F**. Write a single line of plain text and press Enter. The number appears after the word or selection. The note appears at the end of the draft. **Ctrl Enter** moves between the two. A single Undo removes both additions.

The full Page uses the same Markdown document, history and save path as the rest of the editor. Numbering skips existing, unresolved and literal numeric references. The insertion checks the document session, revision and selection. It also parses the result before accepting it. This first action supports plain paragraph text. It refuses ambiguous selections, nested blocks, links, code and formatted note bodies. Markdown view remains available for more complex notes.

Linux build `23c3b062` on an isolated display. [The dialog](workspace-examples/writer-add-footnote.png) opened via the toolbar and again via Ctrl Alt F after Escape, without a refocus click. The existing note 1 and unresolved marker 2 remained intact. Ctrl Enter selected [the new definition](workspace-examples/writer-new-definition.png) and returned to 3. `sdk/check-insert-footnote.py` checked autosave, explicit save, both clipboard values, Undo and Redo against exact Unicode CRLF bytes, then entered a Find query without changing the draft. No novel metadata appeared. The initial script released Ctrl before the clipboard action registered. Reusing the existing navigation script's modifier timing resolved that test failure. The same build passed `sdk/check-page-navigation.py` with `--repeated` and `--styled`.

## Numbering a passage in Compose

Put the cursor in a single-line paragraph or select all lines of one paragraph. Choose **Numbers** to turn each line into a numbered item. Select the whole list and choose **Numbers** again to remove the numbering. Undo restores the previous Markdown, including the original punctuation and spacing of imported numbers.

The command checks the parsed block before and after the change. Partial lists, multiple paragraphs, nested blocks, task boxes and ambiguous continuations stay intact. Use Markdown for those structures. Compose, selected-passage Focus and manuscript progress exclude recognised simple list markers from the word count. Numbers in the prose still count.

The Rust tests cover a backwards selection through item ten, Unicode, inline emphasis, a link target, CRLF, zero-padded numbers with a closing parenthesis and refusals. Run the isolated Linux checks with the same binary.

```sh
env -u DISPLAY -u WAYLAND_DISPLAY python3 sdk/check-page-formatting.py "$QT" "$OUT/numbers"
env -u DISPLAY -u WAYLAND_DISPLAY python3 sdk/check-page-formatting.py "$QT" "$OUT/paragraphs" --paragraphs
env -u DISPLAY -u WAYLAND_DISPLAY python3 sdk/check-insert-footnote.py "$QT" "$OUT/notes"
```

Linux research build `1da3518c` passed all three checks. In [Compose](workspace-examples/writer-numbered-lines.png), a four-word draft retained its emphasis and CRLF bytes through numbering, Save, Undo, Redo and removal. Copy included the second number inside the selection. [Focus](workspace-examples/writer-numbered-focus.png) and Compose both showed four words. Escape returned to the same selection. Bullets, multi-paragraph quotation and footnote insertion passed on the same build. No manuscript setup was required.

### Editing a link in Compose

Select words and choose **Link** or press **Ctrl Alt L**. Enter a relative reference such as `notes.md#harbour`, a fragment or an HTTP(S) address. Press Enter to apply. With the cursor inside an existing inline link, the same command shows its destination. **Remove link** keeps the words and their emphasis. Escape cancels. The dialog does not visit the address or read a linked file.

The full Page editor checks the document session, revision and selection before applying one undoable change. It splices the original source and checks the visible text and formatting after parsing. Titles and existing angle delimiters survive a destination edit. Use Markdown for images, reference definitions, multi-line labels, ambiguous boundaries and complex escaped addresses.

Type a filename such as `sea notes (draft).md` directly in the dialog. Compose writes `[Wind](<sea notes (draft).md>)` to disk and shows **Wind** as the linked text. It also accepts parentheses in web addresses. Existing links keep their original spelling when confirmed without edits. Use encoded spaces in web addresses. Leading or trailing spaces, tabs, line breaks and pasted angle delimiters are rejected.

[Edit link at 940 pixels](workspace-examples/compose-edit-link.png) shows the two-row toolbar with Companion open. Run `env -u DISPLAY -u WAYLAND_DISPLAY python3 sdk/check-inline-link.py /path/to/qt /tmp/qt-link` on Linux. Research build `ce534a73b145` passed toolbar insertion, visible selection copy, keyboard destination change, cancellation, removal, undo and redo on an ordinary CRLF file. The probe checked exact saved bytes and absence of novel.json. Rust tests cover reversed Unicode selection, bold labels, titles, other links, stale visible text and ambiguous or invalid input. This does not qualify native Windows or macOS interaction.

For [a filename with spaces and parentheses](workspace-examples/compose-named-link.png), add `--named-drafts` to the command above. Linux build `b6a322905bb3` passed both variants at 940 pixels. The earlier build left the plain sentence unchanged on insertion. The revised check copied the linked word, reopened and copied both destinations, changed the local reference to `https://example.org/Sea_(novel)`, cancelled a further edit, removed the link and verified Undo, Redo and exact CRLF bytes. The named-link workflow passed again on the illustration build `95d9aabf856e`. The Rust checks also retained a Unicode bold label and a separate titled link, including an existing bare destination with parentheses.

### Revising a footnote from the page

Place the caret inside a reference or select its label. Choose **Edit note** beside **Go to note**, or press **Ctrl Alt F**. The [dialog opens with the existing words](workspace-examples/writer-revise-note.png). If several references share the definition, it shows the count before applying the edit. Enter updates the note in one undo step and leaves the reference selected if it was selected before. Use **Go to note** for rich or multi-line content. Outside a note, **Footnote** still inserts a new one.

On Linux research build `6fb9074ad703`, `sdk/check-insert-footnote.py` opened the note from reference 3, changed “North wind.” to “Cold wind.” and saved. Copy returned “3” at the reference and “Cold wind.” after Ctrl Enter. Two rounds of Undo and Redo checked insertion and revision against exact Unicode CRLF file bytes. No novel metadata appeared. A Rust case covered an earlier definition with two differently capitalised references, a reversed selection and a longer Unicode replacement. This caught a parser span that included the terminating CRLF. The single-line check now excludes that terminator.

## Continuing a table in Compose

Choose **Add row** from a cell to insert a blank row just below it. From the last cell, **Tab** also adds a row. Both place the caret in the new row's first cell. From a header, the row appears below the alignment line. In a list, quotation or irregular table, use the Markdown view to preserve the surrounding structure.

[The first new cell](workspace-examples/writer-continue-table.png) on isolated Linux build `7b929ca78ab3`. The check opened an ordinary draft, tabbed from the last cell, saved, entered X and saved again. Undo removed the text and then the row. Redo restored them separately. Clicking **Add row** created another row and Undo removed it. All eight save checks matched the expected Markdown bytes, including the trailing “Tail café.” paragraph and CRLF endings. The same build passed the styled and blank cell navigation checks. No novel metadata was required. Rust tests also cover inserting before a row with a link, middle and final rows, Unicode, a missing final newline and refusing nested structures.

```sh
env -u DISPLAY -u WAYLAND_DISPLAY python3 sdk/check-page-navigation.py "$QT" "$OUT/table" --add-row
```

### Keeping the first character after Tab

A Compose test focused the real editor once, added a row using Tab and sent 波 in the next egui frame without requesting focus again. The empty row appeared, but egui had queued a move to the next control and the character disappeared. The earlier desktop test paused to save between insertion and typing, which concealed the failure.

Compose now cancels that pending focus move when it uses Tab or Shift+Tab to navigate a table. The first cell leaves Shift+Tab available for reverse focus traversal. The shortcut requires an exact modifier match so Alt+Tab cannot trigger a table edit. The editor test verifies the new character, caret, and separate undo and redo steps against CRLF source containing a footnote and Unicode prose.

On isolated Linux, build `369c004192f2` passed `sdk/check-page-navigation.py --add-row` and `--styled`. The updated check sends Tab and the next character back to back without an intervening save or pause. [The saved result](workspace-examples/writer-table-rapid-input.png) shows y in the next column and z in a new row. The test compared both files byte for byte.

#### Native checks for immediate typing

The [native results and source hashes](workspace-examples/writer-native-tabs.json) cover the real egui toolbar and editor in memory. Both native machines used the verified `3bd0a8d6` archive with changed files from the private test tree `204d04977f7e1a5caca30adb2c407871054bb6e8`. The Novelist sources on Windows were identical before and after the final modifier adjustment in qt-app. All three desktop runs included that adjustment. No live desktop received scripted input.

| Environment | Page and Focus | Novelist library |
|---|---:|---:|
| Linux research build | 10 passed | Included in workspace run |
| Windows x64 MSVC on dell | 10 passed | 199 passed, 3 ignored |
| macOS 26.6.2 Apple silicon on macbook | 10 passed | 201 passed, 3 ignored |

The library checks included differently capitalised references to a shared footnote, an earlier definition, refusal of ambiguous notes, header and body row insertion, nested table refusal and Unicode source without a final newline. The native commands used frozen dependencies and the test filters `files::page::` and `files::focus::`. The Windows desktop test executable used the release profile. Its first build from a new directory failed because CMake cached the original path. Reusing that path under the build lock worked. The original tree was restored and its Page hash rechecked. The linker reported LNK4099 for unavailable Microsoft runtime debug information. This was a test build. The shared Windows installer and archive remain unchanged.

Native window-system focus, physical IME candidate placement, screen-reader output and mixed-DPI transitions still require interactive qualification.

## Hearing table context in Compose

When the caret enters a table cell, the focused editor describes the position, for example “Row 2, column 1, Place”. The header counts as row 1. Header cells say “heading” so writing the title does not read it back on each key. A blank heading leaves just the coordinates. The heading comes from the visible page, with a limit of 80 characters followed by an ellipsis for longer headings. The filename stays the accessible name. Moving outside the table clears the description.

The previous build exposed an empty description. An early implementation also used a live region. Orca spoke each move twice, so Compose now changes only the editor description. The [speech checks](workspace-examples/writer-table-speech.json) compare the five expected locations against both Orca and Speech Dispatcher. They also verify the selected text after forward and reverse navigation, insertion at the end of the table, typing without another location announcement, leaving the table and exact saved CRLF Markdown. The link destination in the first heading must stay out of accessible text and speech.

Run these sequentially on an idle Linux test machine with Orca available. Each invocation creates a private desktop, bus, draft, agent home and audio sink.

```sh
env -u WAYLAND_DISPLAY -u DISPLAY /usr/bin/python3 sdk/check-table-accessibility.py target/release/qt target/table-x11.json --orca
env -u WAYLAND_DISPLAY -u DISPLAY /usr/bin/python3 sdk/check-table-accessibility.py target/release/qt target/table-gnome.json --orca --mutter
```

Linux build `60a1d665c410` passed three consecutive runs on each display. Early GNOME runs lost editor focus during startup, saw stale descriptions and once advanced on Shift+Tab. The final harness waits for startup, refreshes the focused entry and sends physical Shift and Tab keycodes through Mutter. Each run independently checks the selection and the spoken sequence. Orca refused to start a concurrent second instance, so the final runs were serial.

The private bus logged AT-SPI add/remove signature warnings. The private ALSA sink captured nonzero samples for each session. These checks establish the text submitted to speech and audio activity across the run. Physical playback, individual utterance intelligibility, Windows screen readers and VoiceOver remain open. This change postdates the shared Windows package.

### Compose toolbar and draft recovery checks

On optimized Linux QT `401b9f0dd9bb`, the [formatted page](workspace-examples/compose-editor-page.png) and [Markdown view after formatting](workspace-examples/compose-editor-markdown.png) use the same draft. The old test clicked the disabled Review control instead of Markdown. Quick Save then produced the correct page edit, `# wAI-native`, while the test expected the source edit, `w# AI-native`. The repaired source and page tests verify those distinct edits and require the original file bytes after deleting the character.

[Isolated X11 results](workspace-examples/compose-editor-probes.json) cover 14 edits and 14 cached project switches per mode including warmup. Two saves per mode verified both disk transitions. The autosave checks used two drafts in each mode, exercised Focus and preserved an external edit. The Breakwater check applied bold, undid and redid it, added italics, changed the heading to a section, a paragraph and back to a chapter, and autosaved the edited heading with the body formatting intact. Separate cases checked a nested link, list and quote projections, fenced text, repeated characters across a bold boundary, and exact Markdown copy.

The Activity check now uses **View → Autosave** to keep a scratch draft unsaved. It made ten measured preview transitions after warmup, verified two recovery checkpoints including the caret, then typed after Escape without clicking the editor. The shared editor probe confirms both saved responses in separate threads using the expected project, prompt and complete reply. A comparison of reply lengths alone could accept answers saved to opposite threads. Swapped replies, a wrong project, duplicate answers and a truncated answer each failed the local negative check.

Run `sdk/measure-editor.py QT --driver nvidia --streams --count 5 --trace` with `--pending`, `--pending --formatted` and `--peek` separately. Run `sdk/check-editor-autosave.py QT` with and without `--source` and `sdk/check-writer-page.py QT OUT` on a fresh private display. The controls use a fixed 1320 × 880 desktop. These concurrent correctness checks do not establish dedicated-host latency or cross-platform input behavior.

The opt-in navigation page selected the edited Unicode heading on the second results page in both views. Copy included the `## ` marker only in Markdown. Replacing and undoing the selection invalidated the old query. Revoking the package before opening the row refused navigation. The file stayed unchanged. In a separate Today check, adding a word to the hidden link title left the visible count unchanged, while adding one word to the prose raised it by one. Restart retained +1 for a fresh baseline and +3 for the migrated baseline that began at +2.

## Spacing beside bold and italic words

Removing the space in `Sea _mist_` now leaves *mist* italic in Page. The file becomes `Sea*mist*` because Markdown treats intraword underscores as literal characters. A working delimiter stays as written. If the adjacent pair needs changing, Page reparses the proposed source and checks the prose and formatting ranges before accepting it. An ambiguous edit can require the Markdown view.

Typing a space immediately before a styled word puts that space outside the opening emphasis. The next letter stays styled. This covers ordinary spaces at the caret, including nested emphasis inside a link. It does not establish arbitrary rich paste or IME behavior.

| Isolated Linux desktop edit | Before | After |
| --- | --- | --- |
| Delete the space before italic *mist* | [Literal underscores](workspace-examples/emphasis-spacing/before-emphasis_space_before-redo.png) | [Italic word](workspace-examples/emphasis-spacing/after-emphasis_space_before-redo.png) |
| Delete the space after bold **Sea** | [Literal underscores](workspace-examples/emphasis-spacing/before-emphasis_space_after-redo.png) | [Bold word](workspace-examples/emphasis-spacing/after-emphasis_space_after-redo.png) |
| Insert a space and then x before bold italic ***mist*** | [Literal stars](workspace-examples/emphasis-spacing/before-emphasis_insert-typed.png) | [Styled xmist](workspace-examples/emphasis-spacing/after-emphasis_insert-typed.png) |

Run `env -u WAYLAND_DISPLAY -u DISPLAY python3 sdk/check-page-boundaries.py QT OUTPUT --scenario emphasis_space_before --scenario emphasis_space_after --scenario emphasis_insert --scenario join --scenario newline` with a fresh output directory. [Binary hashes and observations](workspace-examples/emphasis-spacing/results.json) show 12 failed assertions across the three original examples and all 27 passing across the five final scenarios. Checks include exact saved CRLF bytes, undo, redo, copying the visible prose and absence of manuscript metadata. The scratch files include a second paragraph with accented text.

The same Linux binary passed all three modes of `sdk/check-partial-emphasis.py` and the focused passage check. One initial automation run opened Markdown because the old Italic coordinate now hits that control. The checks now target the current Compose toolbar. They still assert the selected word, exact saved link destination and title, CRLF and undo behavior. The separate Focus toolbar retained its position.

A separate Linux probe varied the two words in `Sea mist` independently across plain, `_`, `__`, `___`, `*`, `**`, `***`, `**_`, `_**`, `*__` and `__*` openings with reversed closers. It called `Page::replace` with `Seamist` and caret 3. In 47 accepted cases the visible string matched and a character sampled in each word kept its original set of styles. All 74 refusals left the source byte-identical. The [nested join follow-up](#joining-words-with-nested-emphasis) covers the earlier refusal of `___Sea___ ___mist___`. This deliberately broad combination check does not estimate how often a writer encounters it.

The same 78 named `qt-novel --lib page::` tests passed on Linux and on dell in Windows Session 0 (`x86_64-pc-windows-msvc`, frozen dependencies). All 798 selected build inputs matched the manifest for private tree `fc21d674d358b86f6cf7ad6fa90161724f9426ee`. These Windows checks exercised the library only. Two SSH attempts to macbook timed out before transfer. The existing shared release was unchanged.

Running the remaining 18 scenarios on this binary added 106 passing assertions across headings, links, lists and quotations. Together the two runs covered all 23 scenarios and 133 assertions in `sdk/check-page-boundaries.py`. Run the command without scenario filters to exercise the entire set.

## Joining words with nested emphasis

Deleting a space or line break between two bold italic words now keeps both styles. The editor preserves the first word’s Markdown spelling even when the second word uses different delimiters or applies the styles in the other order. Undo restores both spellings. Removing a Windows line break next to one emphasized word now checks the entire source range occupied by the line break.

| Linux desktop edit | Previous build | Current build |
| --- | --- | --- |
| Delete the space in `[***one*** ___two___](a.md "Fog")` | [Edit refused](workspace-examples/nested-joins/before-nested_join-deleted.png) | [Joined link](workspace-examples/nested-joins/after-nested_join-deleted.png) |
| Backspace between `__*one*__` and `_**two**_` on successive lines | [Two lines](workspace-examples/nested-joins/before-nested_newline-deleted.png) | [One styled word](workspace-examples/nested-joins/after-nested_newline-deleted.png) |
| Delete the Windows line break after `__Sea__` before plain `mist` | [Visible underscores](workspace-examples/nested-joins/before-emphasis_crlf_after-redo.png) | [Bold Sea and plain mist](workspace-examples/nested-joins/after-emphasis_crlf_after-redo.png) |

The [desktop results](workspace-examples/nested-joins/desktop.json) compare the exact saved source before and after Undo and Redo. All 14 checks passed on the new build, including the selected separator, the copied text after the Windows line break edit and absence of manuscript metadata. Run `env -u WAYLAND_DISPLAY -u DISPLAY python3 sdk/check-page-boundaries.py QT OUTPUT --scenario nested_join --scenario nested_newline --scenario emphasis_crlf_after` in a fresh output directory.

The [726-case comparison](workspace-examples/nested-joins/matrix.tsv) repeats the earlier 121 spelling combinations across a space, LF, CRLF, Unicode words, two distinct links and a CRLF inside one titled link. An exact result requires the expected visible text and the same set of formatting marks at each surviving character. The link checks also inspect the original target and title. Refusal requires unchanged source bytes.

| Original result | After nested joins, exact | After nested joins, refused | Final, exact |
| --- | ---: | ---: | ---: |
| Correct text and styles | 288 | 0 | 288 |
| Refused | 220 | 213 | 433 |
| Exposed markup | 4 | 1 | 5 |

The first fix joined all 36 pairs of fully nested spellings. That raised the original space-only set from 47 to 83 exact edits out of 121. The [mixed-style follow-up](#joining-words-with-different-styles) covers the remaining 38 and the fifth Windows case. Partial inner spans and hidden link boundaries remain protected. These are constructed cases, not estimates of editing frequency.

The intermediate build passed the same 81 named Page library tests on Linux and Windows. The new regressions include 363 Unicode separator cases, 72 joins inside a titled link and refusals with hidden boundaries or partial inner spans. Dell verified 798 selected inputs for private source tree `1c9d11cb844fc5212b67b715413a8742c4f44c80` before testing with frozen dependencies in Windows Session 0. Graphical checks used isolated Linux Xvfb. Macbook was unreachable over SSH. The shared release remains unchanged.

## Joining words with different styles

Where the words share a style, it continues across the join. A second style stays on the word that had it. In a link, the label can change while its target and title stay intact. For example, deleting the space in `[*one* __*two*__](a.md "Fog")` produces `[*one**two***](a.md "Fog")`. Both halves remain italic and only the second half is bold.

| Isolated Compose edit | Previous build | Final build |
| --- | --- | --- |
| Both words bold, first also italic | [Before](workspace-examples/nested-joins/before-mixed_left-deleted.png) | [After](workspace-examples/nested-joins/after-mixed_left-deleted.png) |
| Both words italic inside a link, second also bold | [Before](workspace-examples/nested-joins/before-mixed_right-deleted.png) | [After](workspace-examples/nested-joins/after-mixed_right-deleted.png) |

All ten [selection, save, undo, redo and metadata checks](workspace-examples/nested-joins/mixed.json) passed. To reproduce them, use `--scenario mixed_left --scenario mixed_right` with the isolated desktop command above.

The [probe](workspace-examples/nested-joins/probe.rs) compared each surviving character’s styles in all 726 cases. All 214 previously refused cases now passed. The 512 successes from the preceding build retained identical source bytes. This includes the 121 pairs with separate titled links and the 121 with one enclosing link. The editor still refuses ambiguous joins that would erase hidden link boundaries, pair duplicate styles or merge two nested spans covering different portions of the same word.

For a local rerun, build the library and use the matching Rust toolchain.

```sh
cargo build --locked -p qt-novel --lib
rustc --edition 2024 docs/workspace-examples/nested-joins/probe.rs -L dependency=target/debug/deps --extern qt_novel=target/debug/libqt_novel.rlib -o target/joins-probe
target/joins-probe > target/joins.tsv
awk -F '\t' '$4 != "exact" { bad++ } END { exit NR != 726 || bad != 0 }' target/joins.tsv
```


The normal debug build produced byte-identical output to the research build for this probe. On the final source, Linux and Windows passed the same 82 named Page tests. Dell verified all 798 selected inputs for tree `d5f87fa6362fc1a7d4381f987009578eddc73dcb` before running `cargo test --frozen --target x86_64-pc-windows-msvc -p qt-novel --lib page::` in Session 0. Windows desktop behavior and macOS were not exercised for this change.

The [final desktop run](workspace-examples/nested-joins/final-desktop.json) passed 157 checks across all 28 scenarios in `sdk/check-page-boundaries.py`. Three independent groups ran on isolated Xvfb displays. All observations from the three nested and Windows line break cases matched the intermediate build, alongside the two new mixed-style cases.

## Pasting a phrase with surrounding spaces

In Compose, pasting a single line at the beginning of a bold or italic word keeps the words styled. Spaces touching the opening delimiter go before it. When the selection reaches the end of the styled text, trailing spaces go after the closing delimiter. Spaces within the phrase are untouched. Inside a link, the padding stays in the label and the destination and title stay as written.

| Isolated Linux clipboard action | Previous build | Current build |
| --- | --- | --- |
| Paste ` 海 ` before bold *mist* | [Exposed stars](workspace-examples/paste-emphasis/before-paste_start-pasted.png) | [Formatted text](workspace-examples/paste-emphasis/after-paste_start-pasted.png) |
| Replace the bold italic label *mist* with ` Café 海 ` | [Refused](workspace-examples/paste-emphasis/before-paste_replace-pasted.png) | [Updated label](workspace-examples/paste-emphasis/after-paste_replace-pasted.png) |

[Exact clipboard and source results](workspace-examples/paste-emphasis/desktop.json) record eight failures in twelve assertions before the fix. Both new scenarios and the existing link and single-space scenarios passed all 25 assertions on the current build. These include typing X immediately after paste, undoing the typed character and paste separately, redoing the paste, copying visible text, saving exact CRLF bytes and checking that no manuscript metadata appeared.

Run `env -u WAYLAND_DISPLAY -u DISPLAY python3 sdk/check-page-boundaries.py QT OUTPUT --scenario paste_start --scenario paste_replace --scenario link --scenario emphasis_insert` with a fresh output directory. The test supplies and reads back the clipboard only on a private display.

The native egui test `formatted_paste_and_ime_commit_keep_whitespace_at_emphasis_edge` sends Paste and IME events separately and checks transient preedit, the committed source and the next character’s caret. The Page regression `padded_phrase_preserves_authored_styles_and_link_boundaries` covers 100 insertions and replacements in plain and linked emphasis. One previously rejected replacement now has an exact representation. Replacing the last letter in `**abc**` with `X ` yields `**abX** `. A replacement that would hide new markup within the surviving style still leaves the original file untouched.

On private tree `ef0fdd14f59d9bf69ff60b3dd15190e8f1090d0a`, all 83 named Page library tests passed on Linux and on dell in Windows Session 0 after verifying 798 inputs. The 726 join comparisons retained byte-identical results. This verifies single-line plain-text clipboard input and generated egui events. It leaves physical input methods, multiline rich paste and Windows and macOS desktop interaction open. Macbook was unreachable over SSH.

## Pasting paragraphs in Compose and Focus

A soft line break stays inside bold, italic or linked text. A blank line ends one paragraph and begins another. Page repeats the original Markdown delimiters around each nonempty paragraph, preserving the spelling of emphasis, the link destination and its title. Padding and blank lines stay outside the formatting.

| Edit in an existing Markdown draft | Previous build | Current build |
| --- | --- | --- |
| Paste two paragraphs before bold *mist*, then type X | [Literal stars](workspace-examples/paragraph-paste/before-paste_paragraph-pasted.png) | [Styled paragraphs](workspace-examples/paragraph-paste/after-paste_paragraph-pasted.png) |
| Replace the bold italic label in a titled link | [Edit refused](workspace-examples/paragraph-paste/before-paste_link_paragraph-pasted.png) | [Two linked paragraphs](workspace-examples/paragraph-paste/after-paste_link_paragraph-pasted.png) |

In [Focus](workspace-examples/paragraph-paste/focus-pasted.png), selecting just the middle two letters of *mist* and replacing them with two paragraphs left the first and last letters outside the focused selection. Copy returned only the inserted passage. Saving, undoing, redoing and [returning to Compose](workspace-examples/paragraph-paste/focus-return.png) preserved both surrounding fragments, the two link destinations and titles, and the remainder of the CRLF draft.

The [55-case comparison](workspace-examples/paragraph-paste/cases.tsv) covered insertion at the opening delimiter, insertion inside a word and full replacement across five spellings. The previous build exposed markup in 15 cases and refused 30. All 55 now projected the requested text. The library tests also compare exact source bytes for 36 combinations of style, link, padding and file line endings. The prior 726 separator checks produced byte-identical results.

The [Wayland input-method check](workspace-examples/paragraph-paste/wayland.json) used the [private compositor command](#composing-text-in-focus) above. After cancellation and one single-line commit and undo, a second composition [committed two paragraphs](workspace-examples/paragraph-paste/wayland-commit.png). AT-SPI read the exact four-character passage with the caret at 4. Undo restored the original six-character selection. The candidate appeared during preedit and the sampled area returned to its baseline on cancellation. The accessibility bridge emitted signature warnings, but the asserted text, caret and selection queries passed. This used a test input method. Physical keyboards and input methods still need qualification.

The automatic split applies to plain prose inside complete formatting spans in a top-level paragraph. It preserves existing line endings outside the edit and normalizes incoming Windows clipboard newlines for caret movement. It declines ambiguous partial wrappers, new block syntax that changes the projection, and repeated markup that would add more than 256 KiB. This covers text clipboard content. Pasting HTML or RTF formatting remains separate.


The [desktop receipt](workspace-examples/paragraph-paste/desktop.json) records 189 unique assertions across all 33 scenarios in `sdk/check-page-boundaries.py`. One isolated batch stopped after nine complete scenarios. The remaining two and a repeat of the first paste were run separately. The matching repeat is counted once. Run `env -u DISPLAY -u WAYLAND_DISPLAY python3 sdk/check-page-boundaries.py QT OUTPUT --scenario paste_paragraph --scenario paste_link_paragraph --scenario focus_paste_paragraph` in a fresh directory to reproduce the new interactions.

Linux and Windows passed the same 86 named Page library tests on private tree `ed79ed5573b7a514423fd8a64290a0cb986c8c91`. Dell verified all 799 selected source inputs before running the frozen library tests in Windows Session 0. Graphical checks ran on Linux. The native egui test also exercised Paste and IME commit with both LF and CRLF input, then typed X at the resulting caret. Windows and macOS desktop interaction remains open.

### Pasting a soft line break into a list or quotation

In Compose, pasting two lines of prose into a simple item keeps them together when Markdown parses the second line as a continuation. The first line retains its bullet or quotation rule. The editor does not add a new item, repeat a marker or expose a link destination. A single newline in the source stays a single newline, including the two bytes of a Windows line ending.

| Paste between the middle letters of *mist* | Before | After |
| --- | --- | --- |
| Bold link in a list | [Paste refused](workspace-examples/soft-breaks/baseline-soft_list.png) | [Both lines linked](workspace-examples/soft-breaks/after-ui-soft_list.png) |
| Bold italic quotation | [Paste refused](workspace-examples/soft-breaks/baseline-soft_quote.png) | [Quotation preserved](workspace-examples/soft-breaks/after-ui-soft_quote.png) |
| Plain list | [Markdown dash exposed](workspace-examples/soft-breaks/baseline-soft_plain.png) | [Bullet preserved](workspace-examples/soft-breaks/after-ui-soft_plain.png) |

In [Focus](workspace-examples/soft-breaks/soft_focus-pasted.png), the test selected only the middle two letters of the bold link. Copy returned just the two pasted lines. Undo restored the original, Redo reinstated the edit and [returning to Compose](workspace-examples/soft-breaks/soft_focus-return.png) revealed the preserved surrounding letters and the original bullet. The link still pointed at `a.md` with the title `Fog`.

This applies to flat lists of simple paragraph items and single-paragraph quotations. Enter and the block buttons still require unambiguous, explicitly marked structures. Nested lists with continuation lines, task syntax and complex quotations retain the literal fallback. A blank line can start a different Markdown block and is outside the soft-break behavior.

[Saved bytes and visible text](workspace-examples/soft-breaks/receipts.json) were checked in private Linux Xvfb sessions with `sdk/check-page-boundaries.py`. The previous desktop failed 11 of 21 assertions across `soft_list`, `soft_quote` and `soft_plain`. Build `b4992d5683fe` passed all 21, plus 16 in `focus_soft_link` and `focus_paste_paragraph`, and 18 in `list_link_enter`, `quote_link_enter` and `list_nested`. The drafts retained CRLF and no novel.json appeared.

The same 87 named Page library tests passed on Linux and on dell in Windows Session 0. All 799 selected build inputs matched tree `448601b3bb1e386c2c18401accaf1717350c8e77`. These Windows tests did not exercise a graphical session. The Linux workspace passed 1,784 tests with 45 ignored. Formatting and strict workspace Clippy passed.

### Pasting paragraphs inside nested formatting

A writer can select **is** in the word *mist* inside a longer link, enter Focus, and paste two paragraphs. Returning to Compose shows “In blue m海” and “霧t falls now”. Only the two fragments of the original bold word are bold. Both parts of the link keep the same destination and title. The surrounding words occur once.

[Before in Compose](workspace-examples/nested-paragraphs/before.png) · [After in Compose](workspace-examples/nested-paragraphs/compose.png) · [Returning from Focus](workspace-examples/nested-paragraphs/return.png)

The editor repeats only the required Markdown delimiters at paragraph boundaries. It reparses the result and checks visible text, style ranges and surrounding marks. In a middle paragraph, adjacent bold and italic delimiters can parse in either order if they still cover exactly the same characters and links keep their depth. This first pass handled coincident or strictly enclosed spans in a top-level paragraph. The following check extends it to shared edges and neighbouring formatting.

The [original probe](workspace-examples/nested-paragraphs/before.tsv) refused 28 of 35 edits. The [updated probe](workspace-examples/nested-paragraphs/after.tsv) projected the intended text in all 35 across seven formatting combinations. Each row gives source wrapper, selection within “mist”, paste, result, saved Markdown and visible text.

The [desktop and library receipts](workspace-examples/nested-paragraphs/receipts.json) compare the original nine failed assertions with 15 passing checks on the same two drafts. Four earlier scenarios passed another 28 checks. These cover CRLF, typed text after paste, clipboard contents, Undo, Redo, returning from Focus and ordinary Markdown without manuscript metadata. Reproduce the desktop cases on an isolated Linux display with a fresh output directory.

```sh
env -u DISPLAY -u WAYLAND_DISPLAY python3 sdk/check-page-boundaries.py QT OUTPUT \
  --scenario nested_paragraph --scenario focus_nested_paragraph \
  --scenario focus_paste_paragraph --scenario focus_soft_link \
  --scenario paste_paragraph --scenario paste_link_paragraph
```

Linux and Windows passed the same 88 named Page library tests. Dell verified 799 build inputs for tree `3bf39974cc372083c91409e19b7e06938cd5c13b` in Windows Session 0. The linker reported LNK4099 for missing C runtime debug information. A subsequent Linux-only readiness fixture adjustment did not change Page. Windows desktop interaction, physical input methods and broader document qualification remain open.

### Pasting beside other formatted words

When a bold sentence has separate links on “blue” and “falls”, pasting two paragraphs into the italic word between them now leaves each link where it belongs. When a link covers the whole phrase and just its first word is bold, both paragraphs keep the link and its title. The last word appears only once. These cases extend the previous nested formatting check to styles sharing an edge and to other formatting in the same sentence.

[Before](workspace-examples/sibling-paragraphs/before.png) · [Compose after paste](workspace-examples/sibling-paragraphs/compose.png) · [Back from Focus](workspace-examples/sibling-paragraphs/return.png)

The editor finds enclosing styles at the source selection and keeps untouched runs on the original side of the paste. After parsing the new Markdown, it checks projected ranges and surrounding source positions. It permits a different order of bold and italic only within the same uninterrupted range of emphasis. A selection crossing a link boundary, a new block of another type or a change to the visible text can still cause a refusal.

The [baseline](workspace-examples/sibling-paragraphs/before-matrix.tsv) matched 12 of 60 edits. The [new build](workspace-examples/sibling-paragraphs/after-matrix.tsv) matched all 60, including a soft break, partial and full replacements, insertion and a three-paragraph paste across twelve source patterns. Columns give the original phrase, selection within “mist”, clipboard text, verdict, actual file and expected file. Each success also required exact visible prose.

Repeat the two new journeys on Linux with a fresh output directory. The [receipts](workspace-examples/sibling-paragraphs/receipts.json) include the actual and expected text for the same cases before and after, plus the six preceding scenarios.

```sh
env -u DISPLAY -u WAYLAND_DISPLAY python3 sdk/check-page-boundaries.py QT OUTPUT \
  --scenario sibling_paragraph --scenario focus_sibling_paragraph
```

Owner476 passed all 15 new desktop checks after nine baseline failures. The previous six scenarios passed another 43 checks. Linux and Windows passed the same 89 named Page library tests. Dell verified 799 inputs from tree `dbd275394e4aa8c9b53535e8a195e06024a70ed9` in Session 0. Windows reported LNK4099 for missing C runtime debug information. The desktop runs used isolated Linux displays. Macbook timed out on SSH.

### Selecting across bold and italic text

In “Before one **two** three after”, select “ne tw” and click Italic. Previously the toolbar left the file unchanged. Now the selected letters become italic and “two” stays bold. The selection remains available for typing or another formatting action. The same rule applies to Bold across an italic phrase. Removing bold from the middle letter of “two” and applying it again restores the single bold word.

[Toolbar result](workspace-examples/mixed-emphasis/mixed-italic.png) · [Restored word](workspace-examples/mixed-emphasis/mixed-rejoined.png) · [Test receipts](workspace-examples/mixed-emphasis/receipts.json)

The editor splits the requested style at crossed formatting boundaries and verifies the result by parsing the Markdown again. An existing link or other style must keep its range. A matching marker directly beside the selection can rejoin a word. A partial selection of an already mixed version of the requested style can still be ambiguous. Narrow the selection when a change is refused. Use Undo for the exact previous source, since a second formatting action can use a different Markdown spelling.

The [comparison program](workspace-examples/mixed-emphasis/compare.rs) tried both styles on each nonempty selection without edge whitespace in twelve ASCII samples. It reversed selection direction for the second toggle. Baseline library owner475 and desktop baseline owner476 shared the same formatting code.

| Outcome after two toggles | Before | Owner477 |
| --- | ---: | ---: |
| Exact original source | 1,258 | 1,558 |
| Same prose and styles on non-space characters, different markup | 13 | 23 |
| Second operation refused | 127 | 0 |
| First operation refused | 754 | 571 |

All 1,258 previously exact cases remained exact. The 23 differences include underscores rewritten with asterisks and a single span restored as separate spans around a space. The comparison checks non-space character formatting in those cases. It does not establish equivalent styling of spaces. Separate tests cover Unicode, titled links and Windows line endings.

Run `env -u DISPLAY -u WAYLAND_DISPLAY python3 sdk/check-partial-emphasis.py QT OUTPUT --mixed-style` with a new output directory. The Linux desktop exercised the toolbar, reverse keyboard selection, selected text, disk bytes, Undo, Redo and restoring the middle letter. The default, `--partial-link` and `--soft-lines` runs also passed on the same build, including Focus. Dell verified 799 inputs for tree `05b756015e5bde0ba6ff3fabade7bd3cfc4fb835` in Windows Session 0. Linux and Windows passed the same 90 Page tests. Windows reported LNK4099 for missing C runtime debug information. Graphical Windows testing remains separate.

### Extending bold or italic into plain prose

In “Before one **two** three after”, select “ne tw” and click Bold. The result is “Before o**ne two** three after”. The final “o” keeps its bold style because it was outside the selection. Press Ctrl+B again to clear the selected letters, leaving “Before one tw**o** three after”. Use Undo to recover the original mix of styles.

[After applying Bold](workspace-examples/extend-emphasis/extend-bold.png) · [After clearing the selection’s style](workspace-examples/extend-emphasis/extend-remove.png)

Focus keeps the edit within the displayed passage. If the selected style continues outside the passage, [Show full document](workspace-examples/extend-emphasis/extend-focus-boundary.png) gives access to the complete phrase. [A wider excerpt](workspace-examples/extend-emphasis/extend-focus.png) allows the same change in Focus. The isolated check verified the refused edit left both the saved source and clipboard selection unchanged.

The editor moves the existing delimiter or joins the two ends of separate runs. It can replace underscores with asterisks when the new boundary falls inside a word, where Markdown would display literal underscores. The candidate must parse to the intended ranges and preserve the visible text and unrelated marks. Crossing partial links or more deeply nested styles can still cause a refusal.

The [coverage probe](workspace-examples/extend-emphasis/coverage.rs) exercised the same twelve samples as the preceding comparison. It checked both selection directions, visible text, destinations and individual non-space characters for Bold, Italic and Link. It attempted a second toggle with the reverse selection. The [results](workspace-examples/extend-emphasis/receipts.json) separate an exact source round trip from toggling a previously mixed selection to a uniform style and back to plain text.

| Result across 2,152 selections | Owner477 | Owner478b |
| --- | ---: | ---: |
| First action refused | 571 | 307 |
| Second action recovered exact Markdown | 1,558 | 1,558 |
| Second action reversed the style on selected characters with different Markdown | 23 | 287 |

All 264 newly accepted selections passed the character checks, including 179 Bold and 85 Italic actions. The first implementation left duplicate emphasis on 12 of these after the second toggle. The final check covered both ends of the selection. The samples use ASCII and exclude selections with edge whitespace. Separate Rust tests cover Unicode, link titles and CRLF.

Run `env -u DISPLAY -u WAYLAND_DISPLAY python3 sdk/check-partial-emphasis.py QT OUTPUT --extend-style` in a fresh directory. The original desktop left the file unchanged on the first click. The updated run checks the toolbar, reverse keyboard selection, exact saved bytes, the second toggle, Undo, Redo, the Focus boundary and editing the wider excerpt without a manuscript.

All five isolated desktop journeys passed on Linux. The comparison of named Page tests matched 92 passes on Linux and Windows. Dell verified all 799 selected inputs for tree `af386377f20524f220cb9eead391c4924d394972`. Windows ran in Session 0 and reported LNK4099 for missing C runtime debug information. Windows graphical interaction remains unverified.

### Formatting across a linked word

When “two” is a bold link, select the last two letters of “one” through the first two letters of “two” and click Bold. The selected letters are now bold and the last letter of “two” retains its original style. Clicking Bold again leaves just that last letter bold. The label stays linked to the same file with the same title. Undo restores the exact previous file.

[Selection](workspace-examples/nested-emphasis/nested-selection.png) · [After Bold](workspace-examples/nested-emphasis/nested-bold.png) · [Reverse selection](workspace-examples/nested-emphasis/nested-reverse.png)

If a single delimiter pair cannot represent the change, the editor splits the requested style at the other inline boundaries. Only the requested style’s delimiters are spliced. The editor reparses the result and checks the visible text, style ranges, link destinations and titles. This additional path requires one top-level prose paragraph containing text, links or emphasis. It declines paragraphs with code, images, references or other unsupported constructs. The editor still uses the earlier direct editing path where possible.

The [comparison program](workspace-examples/nested-emphasis/coverage.rs) ran on both the previous and revised libraries. With no argument it repeats the twelve earlier samples, excluding edge whitespace. With `--extended` it exercises twelve other samples including Unicode, CRLF, surrounding spaces, escapes, illustrations and footnotes. Each selection was tested in both directions. The program compares the projected prose, non-space character styles and link destinations. It checks literal titles and line endings on the supplied fixtures. Counts are per selection and formatting action, with the reverse selection checked within that case.

| Result | Previous set of 2,152 | Wider set of 6,782 |
| --- | ---: | ---: |
| First change refused before → after | 307 → 0 | 2,914 → 1,576 |
| Exact original source after two toggles | 1,574 | 3,018 |
| Other valid reversal of the selected style | 578 | 2,188 |
| Accepted first changes with a failed check | 0 | 0 |
| Second change refused after a successful first change | 0 | 0 |

The [receipts](workspace-examples/nested-emphasis/receipts.json) include transitions for each outcome. The wider baseline had 197 first-action discrepancies, including toolbar state on selections with edge whitespace. It had 33 unexpected second-action results and 34 second-action refusals. The updated probe found none. Four wider samples previously restored the original markers after wrapping already italic words a second time. The toolbar now recognises those adjacent italic words as selected, clears their style and restores italics with one pair of markers. Undo remains the exact source recovery action. All 1,576 remaining refusals were in samples containing escaped punctuation, images or footnotes. The results cover the listed samples only.

Run `env -u DISPLAY -u WAYLAND_DISPLAY python3 sdk/check-partial-emphasis.py QT OUTPUT --nested-style` with a fresh directory for the isolated desktop case. The previous build left the file unchanged. Six Linux desktop journeys passed on the revised binary, including both directions of link editing, toolbar state, clipboard selection, saved Markdown, Undo, Redo and the earlier Focus checks. Linux and Windows passed identical sets of 94 Page tests. Dell verified 800 inputs for tree `7109dcf316dc11d39c267d3f7f1a4eec26c5a919` and ran in Windows Session 0. LNK4099 reported missing C runtime debug information. Windows graphical checks and physical input qualification remain open.

### Escaped punctuation in prose

A writer sees and copies `*mist*` when the file contains `\*mist\*`. Selecting one star and typing a replacement removes both source characters. Switching to Markdown selects the complete spelling, and switching back keeps the selection on the same words. Bold uses the existing escapes inside its delimiters. Undo restores the original bytes, including CRLF.

[Compose](workspace-examples/escaped-punctuation/escaped_prose-before.png) · [Markdown selection](workspace-examples/escaped-punctuation/escaped-markdown.png) · [After Bold](workspace-examples/escaped-punctuation/escaped-bold.png) · [Focus](workspace-examples/escaped-punctuation/escaped_focus-selection.png)

The Page projection recognizes Markdown escapes in text, emphasis, headings, link labels and supported lists and quotations. It leaves non-punctuation backslashes visible. The escape scan skips code, image syntax, link destinations, metadata, unsupported tables, footnote definitions and unsupported containers. Use Markdown for literal source edits in those regions.

The [punctuation probe](workspace-examples/escaped-punctuation/probe.rs) checks all 32 ASCII punctuation characters at paragraph start and after a Unicode prefix. Projection failed in all 64 [previous cases](workspace-examples/escaped-punctuation/before.tsv). The [revised cases](workspace-examples/escaped-punctuation/final.tsv) passed projection, both selection directions, insertion on either side, deletion and replacement. Run the [formatting comparison](workspace-examples/nested-emphasis/coverage.rs) separately. All 2,152 original selections passed. With `--extended`, 5,206 selections passed and 1,340 were refused, including 64 in paragraphs with escapes. The new visible text has fewer selectable positions. The 236 fewer refusals than the previous run reflect a smaller selection set.

Run the desktop checks on a fresh isolated display with a different output directory for each invocation.

```sh
env -u DISPLAY -u WAYLAND_DISPLAY python3 sdk/check-page-boundaries.py QT OUTPUT1 --scenario escaped_prose --scenario escaped_focus --scenario escaped_source
env -u DISPLAY -u WAYLAND_DISPLAY python3 sdk/check-page-boundaries.py QT OUTPUT2 --scenario soft_list --scenario soft_quote --scenario nested_paragraph --scenario focus_nested_paragraph
env -u DISPLAY -u WAYLAND_DISPLAY python3 sdk/check-partial-emphasis.py QT OUTPUT3 --nested-style
```

The [verification record](workspace-examples/escaped-punctuation/verification.json) includes the nine failures on the previous desktop, all 23 passing escape checks, regression checks, binary hash and matching test names. Linux and Windows passed the same 96 Page tests. Dell verified 801 inputs and ran `cargo test --frozen --target x86_64-pc-windows-msvc -p qt-novel --lib page::` in Session 0. LNK4099 reported missing C runtime debug information. Windows graphical editing, physical input and accessibility remain open.

### Formatting passages with footnotes and illustrations

A writer can select a sentence containing a complete footnote reference and press Ctrl+B or Ctrl+I. Compose keeps the marker attached to the same definition. Selecting the entire caption of an illustration applies emphasis around the Markdown image, preserving the alt text, destination and optional title. Partial selections inside a protected marker or an image label still require Markdown. Definition prefixes stay protected.

[Bold passage](workspace-examples/inline-references/footnote_format-formatted.png) · [Jump to definition](workspace-examples/inline-references/formatted-definition.png) · [Italic illustration](workspace-examples/inline-references/image_only-formatted.png) · [Illustration and words](workspace-examples/inline-references/image_format-formatted.png)

The [comparison](workspace-examples/inline-references/verification.json) records four failed source and Redo checks in the previous build. The new Linux desktop passed all 18 checks, plus three for jumping from the formatted reference to its definition and back after Redo and saving again. A separate navigation run checked repeated references. Both fixtures use CRLF, Unicode and an ordinary Markdown project. The illustration checks verify formatting and source integrity only. They do not require a local picture to load.

```sh
env -u DISPLAY -u WAYLAND_DISPLAY python3 sdk/check-page-boundaries.py QT OUTPUT1 --scenario footnote_format --scenario image_format --scenario image_only
env -u DISPLAY -u WAYLAND_DISPLAY python3 sdk/check-page-navigation.py QT OUTPUT2 --repeated
```

The [comparison program](workspace-examples/nested-emphasis/coverage.rs) produced identical results for all 2,152 original selections. In the wider set, 24 previously refused footnote selections and eight illustration selections passed both actions. The remaining 6,514 outcomes were identical, including 1,308 refusals. Some refusals reflect protected syntax or selections spanning blocks. Linux and Windows passed the same 98 Page tests. Dell verified 801 inputs and ran in Session 0. The linker reported LNK4099 for missing C runtime debug information. Graphical Windows editing, accessibility and physical keyboard qualification remain open.

### Recovering a formatting selection

If a selection stops inside a footnote marker or picture description, Compose explains what to include. Choose **Expand selection** or press **Ctrl+Shift+Space** on Linux. The highlight grows and the file stays unchanged. Inspect the selected words and press Bold or Italic again to change the draft. If a marker or escaped punctuation needs the word before it, the editor calls that out. Moving the selection clears the suggestion. Focus offers the same action within the excerpt and directs the writer to the full document when more text is needed.

[Footnote](workspace-examples/format-selection/recovery_note-helper.png) · [Including the previous word](workspace-examples/format-selection/recovery_word-helper.png) · [Picture](workspace-examples/format-selection/recovery_mouse-helper.png) · [Focus boundary](workspace-examples/format-selection/recovery_focus-helper.png) · [Formatting inside a link beside a picture](workspace-examples/format-selection/neighboring-image-formatted.png)

The editor checks the requested style against the proposed range before showing the action. It binds the proposal to the document, revision and selection direction. Partial links can now be formatted beside illustrations or references. The editor compares each image and footnote reference with its original source spelling after reparsing. When a whole image needs a style, the delimiters go outside the image.

The [comparison](workspace-examples/format-selection/verification.json) covers 55 isolated desktop assertions, including shortcuts, a mouse click, movement to a different selection, Focus limits, clipboard contents, saved bytes, Undo and Redo. The original 2,152 selections gave identical results. Another 104 of the 6,546 wider selections now accept both toggles. Of the remaining 1,204 refused requests, 580 have a verified selection expansion. The other 624 cover paragraph boundaries or protected definition prefixes. The [probe](workspace-examples/format-selection/advice.rs) checks both selection directions and retries the requested style. Its [results](workspace-examples/format-selection/hints.tsv) belong to these fixtures. A wider selection is a different edit and is counted separately from direct formatting.

Run the desktop and assistive technology checks with fresh output paths.

```sh
env -u DISPLAY -u WAYLAND_DISPLAY python3 sdk/check-page-boundaries.py QT OUTPUT --scenario recovery_note --scenario recovery_image --scenario recovery_word --scenario recovery_mouse --scenario recovery_stale --scenario recovery_focus --scenario neighboring_image
env -u DISPLAY -u WAYLAND_DISPLAY /usr/bin/python3 sdk/check-table-accessibility.py QT RESULT.json --formatting --orca
```

On [isolated X11](workspace-examples/format-selection/orca.json) the focused entry exposed the footnote advice and shortcut, then cleared the description after movement. Orca and Speech Dispatcher each reported the guidance once. The private audio sink captured nonzero samples. The table retained its row and column descriptions without disclosing the link destination. The accessibility bus emitted signature warnings and a shutdown message. No physical listening check was performed.

The same command with `--mutter` in a [private GNOME Wayland session](workspace-examples/format-selection/mutter.json) produced the same descriptions, selections, guidance and table announcements. The virtual display disconnected during shutdown.

Linux and Windows passed 100 matching Page tests. Dell verified 803 inputs and ran the library tests headlessly in Windows Session 0. The Windows linker reported missing C runtime debug information (LNK4099). The desktop shortcuts and accessibility path still need interactive Windows and macOS verification.

### Native formatting shortcuts and composition

When Compose refuses to format part of a footnote marker, **Expand selection** highlights the entire marker. Apply Bold or Italic separately. Focus keeps the selection within its excerpt. Open the full document if the marker extends beyond it.

The shortcut uses the modifiers at the instant Space goes down. On the previous Linux desktop, Ctrl+Alt+Shift+Space expanded `海[1` to `海[1]` if Alt was released before the next frame. The new handler ignores extra Alt and repeated presses. The normal Ctrl+Shift+Space command preserves a backwards selection. The native tests drive the Bevy input bridge and egui editor with the press and release in one update. They cover refusal, explicit expansion, applying formatting, Undo, Redo and a bounded Focus excerpt.

Owner484 passed 27 isolated Linux desktop checks. [The extra-Alt capture](workspace-examples/native-formatting/recovery-extra-alt.png) shows the partial selection. On private X11 and GNOME Wayland, AT-SPI activated the button by name and read back the selection from the focused manuscript. The hint cleared, file bytes stayed the same, and Orca and Speech Dispatcher each announced the advice once. Both virtual audio sinks recorded nonzero samples. The accessibility bus emitted signature warnings during the runs. Physical audio remains unverified.

The input-method fixture combines a bold link, a spaced destination and title, Hebrew and Arabic, escaped asterisks, a heading and CRLF line endings. X11 IBus Cangjie and a Sway test input method both exercised insertion at the beginning and replacement of six selected characters in reverse order. Cancellation, committed text, saved Markdown and Undo matched expectations. The [Wayland candidate window](workspace-examples/native-formatting/candidate.png) began at (309, 242) below the first character at (306, 212) with a 13 × 28 rectangle. This measures the virtual compositor at one scale.

Run with a fresh OUT directory, an absolute QT binary path and XML pointing to input-method-unstable-v2.xml. Run the two Orca sessions separately.

```sh
unset DISPLAY WAYLAND_DISPLAY
python3 sdk/check-page-boundaries.py "$QT" "$OUT/page" --scenario recovery_note --scenario recovery_focus --scenario recovery_word
/usr/bin/python3 sdk/check-table-accessibility.py "$QT" "$OUT/x11.json" --expand --orca
/usr/bin/python3 sdk/check-table-accessibility.py "$QT" "$OUT/mutter.json" --expand --orca --mutter
/usr/bin/python3 sdk/check-editor-accessibility.py "$QT" --formatted --ime-link --ibus
/usr/bin/python3 sdk/check-editor-accessibility.py "$QT" --formatted --ime-link --wayland --wayland-ime "$XML"
```

Three more private GNOME sessions used `--formatted --mutter --orca --speech-pcm --reader-events --immediate-home`. Each matched the seven visits to lines 1, 2, 3, 2, 1, 2 and 1 in both speech logs. Every interval had nonzero audio bytes and all 120 caret samples were nonnegative. These results cannot explain an earlier untraced missed announcement.

Linux debug and Windows x64 MSVC release tests passed the same 21 named keyboard, Page, Focus and save cases. Dell verified all 804 inputs before compilation. Windows ran in Session 0 and the linker reported missing C runtime debug information (LNK4099). The Windows executable contains the test harness. It is unsuitable for distribution. The authorized MacBook SSH connection timed out, so this run supplies no new macOS result.

```sh
cargo test --frozen -p qt-app --bin qt -- shortcut_tests desktop_save_includes_same_frame_text files::page:: files::focus:: overlapping_saves_preserve --test-threads=1
cargo test --frozen --release --target x86_64-pc-windows-msvc -p qt-app --bin qt -- shortcut_tests desktop_save_includes_same_frame_text files::page:: files::focus:: overlapping_saves_preserve --test-threads=1
```

### Markdown hard line breaks

In Compose and [Focus](workspace-examples/hard-breaks/hard_focus-before-edit.png), a Markdown hard break is one newline. The writer can select, copy or delete it in either direction. The source retains the original backslash or spaces and LF or CRLF. Joining lines consumes the complete break. Undo restores the original spelling. The code uses the parser's break nodes in projected prose. Literal code, trailing spaces at paragraph boundaries and escaped backslashes remain distinct.

The [linked passage](workspace-examples/hard-breaks/hard-link-edited.png) exercises a backwards selection starting midway through the second line and ending midway through the first. Clearing Bold within the label now preserves the hard break, link destination and title. Subsequent formatting checks the break spelling along with the protected links and references.

[Owner485 results](workspace-examples/hard-breaks/verification.json) compare the same actions in isolated Linux builds. The previous desktop failed 12 of 18 hard-break checks. The new desktop passed all 18 plus 36 escaped punctuation and soft break checks. The [range probe](workspace-examples/hard-breaks/check.rs) exercised 2,016 combinations of endpoints, styles, delimiters and line endings in each direction. All 1,944 selections containing prose changed style and accepted a second toggle. All 72 newline-only selections declined formatting. The probe checks visible text, selected style, destination and break retention. Exact Undo and Redo bytes were checked separately on the desktop.

Private X11 and GNOME Wayland runs read the full projected manuscript through AT-SPI, selected each newline by offset, deleted it, saved and verified Undo against the original Markdown. The bus logged signature warnings and the virtual Wayland display disconnected at shutdown. Interactive Windows and macOS remain open. This slice covers existing Markdown breaks. It adds no new key binding for inserting a hard break.

```sh
unset DISPLAY WAYLAND_DISPLAY
python3 sdk/check-page-boundaries.py "$QT" "$OUT/desktop" --scenario hard_link --scenario hard_break --scenario hard_focus --scenario escaped_prose --scenario escaped_focus --scenario soft_list --scenario soft_quote --scenario soft_plain
/usr/bin/python3 sdk/check-editor-accessibility.py "$QT" --formatted --hard-breaks
/usr/bin/python3 sdk/check-editor-accessibility.py "$QT" --formatted --hard-breaks --mutter
cargo test --locked -p qt-novel --lib page::
```

After Dell reconnected, `cargo test --frozen --release --target x86_64-pc-windows-msvc -p qt-novel --lib -- page:: --test-threads=1` passed the same 103 named tests as Linux. The [receipt](workspace-examples/hard-breaks/verification.json) lists the cases. Dell verified all 804 inputs before the headless Session 0 build. The linker reported LNK4099 for missing C runtime debug information. The authorized MacBook connection timed out.

### Ordered links and emphasis

On the Owner490 extracted Linux desktop, the [Compose](workspace-examples/ordered-links/ordered_link-italic.png) and [Focus](workspace-examples/ordered-links/ordered_link_focus-italic.png) trials opened existing Markdown on private X11. The selection covered “Café pier” in item 12, including a link on “pier” with the title “潮”. Ctrl I added italic to the bold phrase and retained the visible selection. A second Ctrl I restored the original. Undo restored italic and Redo returned to the original. The [14 checks](workspace-examples/ordered-links/result.json) compared the saved source after each step including the title, destination, item 13 and CRLF endings. Neither project gained novel.json. Repeat with `env -u DISPLAY -u WAYLAND_DISPLAY python3 sdk/check-page-boundaries.py "$QT" OUT --scenario ordered_link --scenario ordered_link_focus`. Native Windows and macOS coverage remains open.

### Literal pipes in table cells

A writer can type or paste `A|B` in one table cell. Compose and Focus show those three characters and store `A\|B` in Markdown. Backspace removes the pipe and its hidden escape together. The page maps the first punctuation mark to its full source range even when a parser starts a text node at the symbol. Source mode still shows the authored spelling. The same reversible projection applies to escaped ASCII punctuation in ordinary text, emphasis and link labels. Code and unsupported grids retain their literal spelling. The editor reparses cell changes and checks both the resulting text and table shape.

The [previous desktop](workspace-examples/table-punctuation/old-page.json) failed 12 of 16 assertions. It exposed the backslash and refused a typed pipe. An intermediate build passed the two initial editor journeys but lost the accessible column heading when the first cell character was escaped. The [punctuation probe](workspace-examples/table-punctuation/probe.rs) reproduced that second issue on all 32 plain cells beginning with escaped punctuation. After the correction, [all 256 cases](workspace-examples/table-punctuation/probe-final.log) passed across plain, bold, italic and linked cells with and without a Unicode prefix. Four additional Bold and Italic round trips restored exact source.

Run the following with QT set to the extracted executable and OUT set to a fresh directory. The accessibility checks require the private bus, Orca, Speech Dispatcher and the GNOME test compositor for the second seat.

```sh
unset DISPLAY WAYLAND_DISPLAY
python3 sdk/check-page-boundaries.py "$QT" "$OUT" --scenario table_pipe --scenario table_pipe_focus
/usr/bin/python3 sdk/check-table-accessibility.py "$QT" "$OUT/x11.json" --pipes --orca
/usr/bin/python3 sdk/check-table-accessibility.py "$QT" "$OUT/mutter.json" --pipes --orca --mutter
```

The final Linux desktop `b557386bbea5` from Debian package `f57d450b2217` passed [all 16 checks](workspace-examples/table-punctuation/final-page.json) across [Compose](workspace-examples/table-punctuation/table_pipe-paste.png) and [Focus](workspace-examples/table-punctuation/table_pipe_focus-paste.png). Typing, Undo, Redo, Backspace and paste produced the expected CRLF bytes. Copy exposed the original Unicode, linked label and selected pipe without the destination or escape. No manuscript metadata appeared.

On [private X11](workspace-examples/table-punctuation/final-x11.json) and [GNOME Wayland](workspace-examples/table-punctuation/final-mutter.json), AT-SPI reported the heading `Place|Map` at the first character and reverse Tab selected `|Pier|West`. Tab in the final cell created a fresh row. Both runs saved the expected source and captured the five expected location announcements through Orca and Speech Dispatcher with nonzero virtual audio. Physical playback remains unverified.

The [matched test names and build hashes](workspace-examples/table-punctuation/checks.json) cover 111 Page tests on Linux and headless Windows x64 MSVC on dell. The Windows job verified 807 build inputs before the frozen release-profile test. MSVC reported LNK4099 for missing C runtime debug information. The Linux workspace passed 1,811 tests with 45 ignored, formatting and strict Clippy. MacBook timed out over SSH. Interactive Windows and macOS testing remains open.

### Formatting across table cells

In Compose or Focus, select prose across several cells and use **Bold** or *Italic* from the toolbar or Ctrl+B / Ctrl+I. The first press fills in missing emphasis. A second press removes that emphasis throughout the selection. Use Undo to restore the original mix. The toolbar follows the selected words, ignoring empty cells, padding, guides and the alignment row. A link keeps its destination and title.

The editor computes the affected spans in the visible table, then checks the proposed Markdown by parsing the whole change before applying it. Unsupported code, nested grids or a selection continuing into the next paragraph can prevent the entire edit. Switch to Markdown for unsupported structures. A selection starting on punctuation inside a word may need to include the preceding character.

Owner493 used the Debian package extracted from a locked Linux release build with LTO disabled and 16 codegen units. [Build identities and matched tests](workspace-examples/table-formatting/checks.json) include the private input tree and executable digests. The [previous package](workspace-examples/table-formatting/before.json) failed six of 22 checks. The [keyboard](workspace-examples/table-formatting/after.json) and [toolbar](workspace-examples/table-formatting/toolbar.json) each passed all 22 on isolated Xvfb. The checks cover forward Bold, Undo, Redo, clearing, reverse Italic, visible Unicode selection, exact CRLF Markdown and no manuscript metadata. See [Compose](workspace-examples/table-formatting/table_style-bold.png) and [Focus](workspace-examples/table-formatting/table_style_focus-italic.png). The [literal pipe regression](workspace-examples/table-formatting/regress.json) passed 16 checks.

The [selection probe](workspace-examples/table-formatting/combinations.rs) applied 328 of 368 selections in both directions. Of those, 280 began unstyled and toggled back byte for byte. The other 48 began with mixed styles. All [40 refusals](workspace-examples/table-formatting/final-combos.log) started on a pipe or a literal box drawing character after 海. Including 海 worked in every case. The editor offered that expansion for 24 escaped pipes. The 16 literal box drawing cases required manual expansion.

Linux formatting and strict workspace Clippy passed. The workspace suite passed 1,816 tests with 45 ignored. All 116 named Page tests passed on Linux and on dell with 808 verified inputs in a frozen Windows MSVC release test build. The linker reported LNK4099 for missing C runtime debug information. Windows ran in Session 0. Interactive Windows, macOS and physical assistive input remain open.

Run each check with a fresh output directory and the extracted binary in QT_BIN.

```sh
env -u DISPLAY -u WAYLAND_DISPLAY python3 sdk/check-page-boundaries.py "$QT_BIN" target/table-keys --scenario table_style --scenario table_style_focus
env -u DISPLAY -u WAYLAND_DISPLAY python3 sdk/check-page-boundaries.py "$QT_BIN" target/table-buttons --table-toolbar
```

### Pasting from a mixed clipboard

The same packaged Linux app passed [25 checks](workspace-examples/table-formatting/multi.json) including a plain-text control. A private X11 clipboard offered Unicode text, HTML with a hidden link and italic markup, and RTF with formatting. A separate reader verified all three before Ctrl+V. In both Compose and Focus the two paragraphs inherited the destination's bold style. The saved bytes retained CRLF and excluded the link and foreign markup. Continued typing, Undo, Redo, visible copy and absence of novel metadata passed. This covers a plain-text alternative. Rich-only input, formatting import and other window systems remain unqualified.

```sh
env -u DISPLAY -u WAYLAND_DISPLAY python3 sdk/check-page-boundaries.py "$QT_BIN" target/mixed-paste --scenario mixed_clipboard --scenario mixed_clipboard_focus --scenario paste_paragraph
```

### Pasting a single line break

A copied newline can replace a selected space in Compose and Focus. Typing continues at the start of the next line. Single-line search treats the same line break as a space. QT now passes clipboard text to egui as a paste event. The previous typed-text event dropped a lone LF in the manuscript and retained embedded newlines in the command palette.

Owner494 reproduced [nine failures in 18 checks](workspace-examples/clipboard-newline/before.json) on the previous Debian package. The new [18 checks](workspace-examples/clipboard-newline/after.json) passed with identical expectations in private Linux X11 windows. Each editor began with 海 and 霧 separated by a selected space in an existing CRLF document. After paste, Save, further typing, Undo twice and Redo, the exact bytes matched every step. The palette returned `sea fog` on copy, leaving the underlying draft unchanged both before and after Escape. See [Compose](workspace-examples/clipboard-newline/paste_lf-pasted.png), [Focus](workspace-examples/clipboard-newline/paste_lf_focus-pasted.png) and [search](workspace-examples/clipboard-newline/paste-search.png).

[34 regression checks](workspace-examples/clipboard-newline/regression.json) cover table pipes and mixed-format clipboards with a plain-text alternative. [Package and loopback results](workspace-examples/clipboard-newline/checks.json) include Polish AltGr, US International, immediate Cut or Paste with Save, two exact edit images and a single file URL attachment. Mixed prose and a missing image path stayed literal in the vision request. The extracted executable matched the locked optimized build with LTO off and 16 codegen units. Formatting, strict workspace Clippy and 1,816 tests passed with 45 ignored. These runs do not qualify rich-only clipboards, native Windows or macOS input, or live providers.

```sh
unset DISPLAY WAYLAND_DISPLAY
python3 sdk/check-page-boundaries.py "$QT_BIN" target/paste-line --scenario paste_lf --scenario paste_lf_focus --scenario paste_search
python3 sdk/check-page-boundaries.py "$QT_BIN" target/paste-regression --scenario mixed_clipboard --scenario mixed_clipboard_focus --scenario table_pipe --scenario table_pipe_focus
python3 sdk/check-compose-altgr.py "$QT_BIN" target/paste-altgr
python3 sdk/check-provider-images.py "$QT_BIN" target/paste-images
```

On [native Wayland](workspace-examples/clipboard-newline/native.png), QT itself copied a single line break. An independent wl-paste client read exactly one LF before each paste in Compose and Focus. Both builds exported the correct bytes. The [previous package](workspace-examples/clipboard-newline/native-old.json) failed eight of 12 checks. The [updated package](workspace-examples/clipboard-newline/native.json) passed all 12. Each run verified a focused native QT surface on a private Sway compositor with Xwayland disabled. The outer Xvfb display supplied synthetic keys. No physical desktop or real provider was involved.

With sway, swaymsg, grim and wl-paste available on PATH, run the following command.

```sh
env -u DISPLAY -u WAYLAND_DISPLAY python3 sdk/check-native-line-break.py "$QT_BIN" target/paste-wayland
```

### Isolated Windows clipboard input

Owner495 ran [the native clipboard regression](../crates/qt-app/src/files/page/windows_clipboard.rs) on dell in Session 0. Before opening the clipboard, the dedicated test creates a fresh noninteractive window station and assigns its thread to a new desktop there. It never switches the visible desktop. Failure to establish isolation fails the test.

The test places Unicode text on the Windows clipboard with arboard. It submits Ctrl and V press and release events to QT's actual Bevy shortcut handler in one update. The egui clipboard reader returns one paste event between the V key events. LF, CRLF and a wave emoji followed by CRLF and É each replaced the selected space in a CRLF draft. The formatted editor preserved the expected Markdown buffer and caret, including the next typed character. Single-line search converted one LF into a space.

[Build and test record](workspace-examples/clipboard-newline/windows.json). After checking 809 inputs, the optimized x64 MSVC test executable passed the dedicated case. Its normal run passed the same 21 named keyboard, Page, Focus and Save tests as Linux. The private clipboard case is intentionally ignored in a general run because the window station is process-wide. PowerShell initially returned an empty result when invoking the GUI executable directly. Starting it with explicit redirection and waiting for the process produced the full results and exit code zero. The linker reported LNK4099 for missing C runtime debug information. Linux passed formatting, strict Clippy and 1,816 workspace tests with 45 ignored.

The Windows CI job requests the exact test by name. Its PowerShell result filter rejected a wrong name, zero tests and a skipped case on dell. Hosted CI execution remains open. The test uses native clipboard storage with two clients inside one process, generated Bevy input and an in-memory document. Interactive Windows installation, physical keyboard input, cross-application clipboard transfer, visual and accessible output, and macOS remain separate checks. MacBook was unreachable over SSH.

Run the private test in its own process on Windows. The second command runs the related cases normally.

```powershell
cargo test --locked --release -p qt-app --bin qt -- --ignored --exact files::page::windows_clipboard::private_paste --test-threads=1
cargo test --locked --release -p qt-app --bin qt -- shortcut_tests desktop_save_includes_same_frame_text files::page:: files::focus:: overlapping_saves_preserve --test-threads=1
```

### Deleting the first or last styled word

Selecting just the first word in **blue mist** and pressing Delete leaves the space before **mist**. Cutting just the last word leaves the space after **blue**. Previously Markdown delimiters could become visible and the remaining word lost its styling. Compose and Focus now move only the exposed spaces across the immediately adjacent delimiters. A surviving linked label keeps its destination and title. An edit that would expose Markdown across a soft line break can still be refused.

In headings, only the first space or tab after the opening hashes belongs to the marker. Additional spaces remain visible and editable. Heading level changes preserve that gap. Removing the heading is refused when doing so would turn a leading tab into an indented code block.

Owner496 reproduced [20 failures in 36 checks](workspace-examples/word-deletion/before.json). The [final Linux package](workspace-examples/word-deletion/after.json) passed all 36 with the same expectations. The checks include a forward Delete and backward Cut inside a bold italic link, continued typing, visible copy, exact CRLF bytes, Undo, Redo and absence of manuscript metadata. See [Compose after Cut](workspace-examples/word-deletion/delete_word-last.png) and [Focus after deleting a heading word](workspace-examples/word-deletion/delete_heading_focus-first.png).

The first fix refused 20 heading edits because the parser hid their extra spaces. After correcting that mapping, all [840 cases](workspace-examples/word-deletion/emoji.log) passed the [source and style comparison](workspace-examples/word-deletion/edges.rs). These include ten delimiter spellings, three gaps, two word positions, plain and linked labels across seven contexts. Private X11 and native GNOME Wayland runs also queried the complete focused text, selection and caret via AT-SPI before and after deleting the leading heading word and the trailing linked word. Both verified the saved bytes and Undo. This checks accessibility data. Physical assistive devices and audible output remain separate.

Use the extracted executable from the locked Linux release build with LTO disabled and 16 codegen units. The accessibility runs need the private desktop and bus dependencies used for the hard line break checks.

```sh
unset DISPLAY WAYLAND_DISPLAY
python3 sdk/check-page-boundaries.py "$QT_BIN" target/word-edges --scenario delete_word --scenario delete_word_focus --scenario delete_heading --scenario delete_heading_focus
/usr/bin/python3 sdk/check-editor-accessibility.py "$QT_BIN" --formatted --word-edges
/usr/bin/python3 sdk/check-editor-accessibility.py "$QT_BIN" --formatted --word-edges --mutter
```

[Matched test names and build identities](workspace-examples/word-deletion/checks.json). Linux formatting, strict workspace Clippy and 1,820 tests passed with 45 ignored. All 120 named Page tests passed on Linux and in the Windows x64 MSVC release library build on dell after verification of 810 inputs. Windows ran in Session 0 and reported LNK4099 for missing C runtime debug information. This run does not qualify Windows or macOS desktop interaction.

### Editing checklists

Open an existing Markdown draft in Compose. In a simple checklist, place the caret on a task or select words within it. Choose **Mark done** or **Reopen task** beside the formatting buttons. **Ctrl+Alt+Enter** (Command+Option+Return on Mac keyboards) is the corresponding shortcut. A checked box is excluded from the word count.

Return makes a new unchecked task with the same bullet and indentation. Return again on the empty task to continue as ordinary prose. In Focus, include the checkbox in the passage to change its state. Selecting just the words leaves the checkbox outside the edit.

The checklist stays in the original file. For example, reopening `+ [X] **Read** [notes](notes.md)` changes only the X to a space. Checking it again uses lowercase x. Undo restores the exact previous spelling. A simple list uses one line per item, a bullet or [number](#numbered-checklists), a space, `[ ]`, `[x]` or `[X]`, then a space. Use Markdown mode for multi-line tasks and ambiguous reference links. QT leaves literal checkbox characters in prose alone.

Owner499 verified the extracted Linux x86-64 DEB on private Xvfb. The [previous build](workspace-examples/checklists/before.json) failed seven of nine checks. The [result and executable hash](workspace-examples/checklists/result.json) record 46 passing assertions across [Compose](workspace-examples/checklists/checklist-new-item.png), [Focus](workspace-examples/checklists/checklist_focus-toggle.png), a [selected task](workspace-examples/checklists/excerpt-reopened.png), words without their box, blank exit, ordinary lists and escaped prose. Source checks used an existing CRLF file, bold words and a Unicode link title. Separate domain tests cover indentation, splitting a styled task, literal text and refusing ambiguous replacement. Native Windows, Mac and screen reader behavior remain unverified for checklists.

Reproduce with the extracted executable and a fresh output directory.

```sh
env -u DISPLAY -u WAYLAND_DISPLAY OMP_THREAD_LIMIT=1 python3 sdk/check-page-boundaries.py "$QT" "$OUTPUT" \
  --scenario checklist --scenario checklist_focus --scenario checklist_excerpt --scenario checklist_blank \
  --scenario checklist_words --scenario list_link_enter --scenario escaped_prose
```

On the same package, private X11 and headless GNOME Wayland exposed the checked box as one character through AT-SPI. Shift+Right selected offsets 0–1. Reopening the task kept the caret at 1 and updated the accessible text. Save and Undo preserved the exact CRLF source and link title. Both runs logged AT-SPI signature warnings during accessibility registration or removal. These checks read the text interface directly and do not establish what a screen reader speaks.

```sh
env -u DISPLAY -u WAYLAND_DISPLAY /usr/bin/python3 sdk/check-editor-accessibility.py "$QT" --formatted --checklist
env -u DISPLAY -u WAYLAND_DISPLAY /usr/bin/python3 sdk/check-editor-accessibility.py "$QT" --formatted --checklist --mutter
```

### Nested checklists

Mix checkboxes and ordinary bullets in the same outline. Return at the end of a checked or unchecked task adds an unchecked sibling. If the task has children, the sibling goes [after the last descendant](workspace-examples/nested-checklists/nested_parent.png). Return on an empty final child moves up a level and follows the parent’s style. For instance, a task nested under **8. Parent** becomes [**9.**](workspace-examples/nested-checklists/nested_lift.png) ready for typing. QT refuses to lift an empty task when doing so could move later items under a different parent.

To edit one task in [Focus](workspace-examples/nested-checklists/nested_excerpt.png), select the line including its indentation and box, then press F10. If adding a sibling would cross the [selected passage](workspace-examples/nested-checklists/nested_guard.png), choose **Show full document** first.

Owner500 compared the [previous build](workspace-examples/nested-checklists/before.json) with the [packaged Linux desktop](workspace-examples/nested-checklists/nested_child.png). The previous build failed seven of nine child checks. All [30 nested assertions](workspace-examples/nested-checklists/first-ui.json) and [the 64 regression assertions](workspace-examples/nested-checklists/regression.json) passed on private Xvfb. They check exact source including CRLF, links, titles, retained children, history, Focus boundaries and absence of manuscript metadata. On both X11 and headless GNOME Wayland, AT-SPI reported the indented box as one character at the correct document offset before and after reopening and Undo. The accessibility bus logged signature warnings. Spoken output was not tested.

[Build identities](workspace-examples/nested-checklists/evidence.json) distinguish the DEB tree from the later test tree, which adds only two Rust tests. Formatting, strict Clippy and 1,825 workspace tests passed with 45 ignored. On dell, the frozen release-profile [Page tests](workspace-examples/nested-checklists/windows.txt) passed. These were library checks. Windows desktop interaction remains open. Two SSH connections to macbook timed out before a Mac run could start.

```sh
unset DISPLAY WAYLAND_DISPLAY
python3 sdk/check-page-boundaries.py "$QT" "$OUT/nested" --scenario nested_child --scenario nested_excerpt --scenario nested_guard --scenario nested_parent --scenario nested_lift
python3 sdk/check-page-boundaries.py "$QT" "$OUT/regression" --scenario checklist --scenario checklist_focus --scenario checklist_excerpt --scenario checklist_blank --scenario checklist_words --scenario list_nested --scenario list_lift --scenario list_nested_start --scenario list_link_enter --scenario escaped_prose
/usr/bin/python3 sdk/check-editor-accessibility.py "$QT" --formatted --nested-checklist
/usr/bin/python3 sdk/check-editor-accessibility.py "$QT" --formatted --nested-checklist --mutter
```

### Nested checklist keyboard input on Windows

The selected Focus test opens only the indented child, sends the completion shortcut through the production Bevy keyboard adapter, inserts a sibling with an egui Return event, then sends Undo twice through Bevy. Every revision is compared with the full expected Markdown including the parent, following note, accent, hidden link destination, Unicode title and CRLF. The [Windows executable passed all four runs](workspace-examples/windows-relocation/native.txt). The same test passed in the Linux workspace suite. This is in-process input. It does not exercise an installed window, physical keyboard, native input method or disk saves on Windows.

### Numbered checklists

In Compose or Focus, put the caret on a numbered task and press **Ctrl+Alt+Enter**. The checkbox changes state and the number stays editable. The toolbar offers **Reopen task** or **Mark done**. Press **Return** to continue a list. After `09) [X] Read the draft`, the [next line](workspace-examples/numbered-checklists/numbered_checklist-new-item.png) starts with `10)` and an empty box. The stored Markdown uses `10) [ ] `. **Undo** restores the previous spelling, including an uppercase X.

Continue either a period or closing parenthesis, using one space before and after the box. The new number keeps the existing minimum digit width. Existing siblings keep their original numbers. Return on a parent inserts its sibling after all its children. Return on a final empty child follows its parent's list style. Use Markdown for multi-line tasks, ambiguous link labels and list markers outside the supported syntax. The editor declines automatic continuation beyond nine digits.

Owner505 compared the [previous desktop](workspace-examples/numbered-checklists/before.json) with the extracted [Linux package](workspace-examples/numbered-checklists/evidence.txt). The old build failed 16 of 20 assertions. The new build passed [all 20](workspace-examples/numbered-checklists/after.json) across [Compose](workspace-examples/numbered-checklists/numbered_checklist-toggle.png) and [Focus](workspace-examples/numbered-checklists/numbered_checklist_focus-new-item.png), including saved CRLF, emphasis, a link with a Unicode title, exact Undo and Redo. [94 related checks](workspace-examples/numbered-checklists/regressions.json) passed across 15 existing scenarios. AT-SPI clients selected the box, verified its caret, toggled, saved and undid on private X11 and GNOME Wayland sessions. These checks do not establish audible output or physical keyboard behavior. Linux formatting, strict Clippy and 1,830 workspace tests passed, with 45 ignored.

```sh
unset DISPLAY WAYLAND_DISPLAY
python3 sdk/check-page-boundaries.py "$QT" "$OUT" --scenario numbered_checklist --scenario numbered_checklist_focus
/usr/bin/python3 sdk/check-editor-accessibility.py "$QT" --formatted --numbered-checklist
/usr/bin/python3 sdk/check-editor-accessibility.py "$QT" --formatted --numbered-checklist --mutter
```

On dell, the [optimized Windows MSVC library](workspace-examples/numbered-checklists/windows.txt) passed 127/127 Page tests after checking all 816 build inputs. The test names matched the Linux suite exactly, including numbered sibling insertion and the atomic checkbox. The command was `cargo test --frozen --release --target x86_64-pc-windows-msvc -p qt-novel --lib -- page:: --test-threads=1`. Session 0 covers the document model only. Interactive Windows editing and accessibility remain open.

### Creating checklists

In Compose or Focus, put the caret on a blank line or select the lines to change. Choose **Checklist** or press **Ctrl+Alt+U** (**Command+Option+U** on macOS). The [compact toolbar](workspace-examples/creating-checklists/task-button-before.png) shows a checked box after Quote. The button has the accessible name Checklist. The [wider toolbar](workspace-examples/creating-checklists/make_tasks_focus-created.png) shows the text label.

Plain lines become unchecked tasks. Existing bullets and numbers keep their marker, indentation and delimiter. In a [mixed selection](workspace-examples/creating-checklists/make_tasks_numbered-created.png), existing completed tasks stay completed. On a single task use **Mark done** or **Reopen task** to change completion. **Ctrl+Alt+Enter** still changes completion. [Remove box](workspace-examples/creating-checklists/task-button-applied.png) keeps the list and drops the box. The checklist shortcut on an all-task selection removes all selected boxes, including completion marks. Undo restores the exact Markdown. Each operation is local to the current document.

Page verifies the projected result before applying it. The command shares the block editing limits of 200 selected lines and 256 KiB of source. It declines ambiguous selections including quotes mixed with prose, code, shortcut references and multiline list continuations. Selecting blank separators between paragraphs is unsupported. A single empty line can start a task where it will not capture the following paragraph.

Owner507 compared [the earlier package](workspace-examples/creating-checklists/before.json) and [the extracted Linux DEB](workspace-examples/creating-checklists/after.json) in separate private X11 desktops. The old build failed 12 of 18 assertions, including losing the selection's contents when the unhandled shortcut reached the editor. The first implementation wrapped a single extra button onto another line and moved the page. The final package passed all 30 assertions across six scenarios, including both mouse actions, keyboard formatting, preserving Unicode links and CRLF, three mixed list items, starting on a blank line, a refused quotation and no novel.json. [Package and accessibility checks](workspace-examples/creating-checklists/evidence.txt) include the X11 and GNOME Wayland AT-SPI text, caret, create, complete, remove, Save and three Undo operations. Both accessibility clients found Checklist, Mark done, Reopen task and Remove box. The original Bullets, Quote and Numbers checks passed alongside [136 assertions across 19 related scenarios](workspace-examples/creating-checklists/regressions.json). Formatting, strict Clippy and 1,833 Linux workspace tests passed with 45 ignored. Physical input, audible screen reader output and other desktop platforms remain unqualified here.

```sh
unset DISPLAY WAYLAND_DISPLAY
python3 sdk/check-page-boundaries.py "$QT" "$OUT" --scenario task_button --scenario make_tasks --scenario make_tasks_focus --scenario make_tasks_numbered --scenario task_guard --scenario task_blank
/usr/bin/python3 sdk/check-editor-accessibility.py "$QT" --formatted --make-checklist
/usr/bin/python3 sdk/check-editor-accessibility.py "$QT" --formatted --make-checklist --mutter
```

The [Windows release library](workspace-examples/creating-checklists/windows.txt) on dell verified 818 build inputs and passed 130 Page tests, with an exact name match to the Linux run. This included adding tasks to blank lines, preserving nested and mixed lists, and rejecting ambiguous structures. The native library check ran in Session 0. The desktop and AT-SPI observations above apply to Linux.

### Checklists in selected passages

Select a complete line in Compose and press F10. In Focus, choose **Checklist** or press Ctrl+Alt+U to make a task. **Remove box** keeps the bullet. Use **Mark done** or **Reopen task** to change completion. If only the start or end of a line is visible, select the whole line in the full document first. The shortcut is also reserved in table cells so that the text editor cannot interpret it as a deletion.

Owner509 replayed the same 23 checks in two extracted Linux packages. [Owner507](workspace-examples/focus-checklists/before.json) failed eight, including a shortcut that deleted the whole selected line or just the selected word. [The corrected package](workspace-examples/focus-checklists/after.json) passed all 23. The test compares saved CRLF bytes including bold text, the accented link label, its destination and Chinese title, and the paragraphs outside Focus. It checks toolbar removal, shortcut creation and removal, Undo, Redo, both clipped ends, a table cell and absence of manuscript metadata.

[Whole line](workspace-examples/focus-checklists/task_passage.png) · [Clipped line](workspace-examples/focus-checklists/task_partial_end.png) · [Build and AT-SPI evidence](workspace-examples/focus-checklists/evidence.txt)

The AT-SPI check opens a draft, selects its first line and enters Focus. Only the eight visible characters are exposed initially. Both private X11 and native GNOME Wayland reported the correct toolbar names, task states, insertion offsets and three Undo steps. Each Save preserved the hidden final paragraph. These checks do not establish physical screen reader output or Windows and macOS UI behavior.

```sh
python3 sdk/check-page-boundaries.py "$QT" "$OUT" --scenario task_passage --scenario task_partial_start --scenario task_partial_end --scenario task_cell
/usr/bin/python3 sdk/check-editor-accessibility.py "$QT" --formatted --make-checklist --focus-passage
/usr/bin/python3 sdk/check-editor-accessibility.py "$QT" --formatted --make-checklist --focus-passage --mutter
```

The same package passed [83 regression assertions](workspace-examples/focus-checklists/regressions.json) across 13 more scenarios including nested tasks, tables, numbered items and Focus recovery. Linux passed formatting, strict workspace Clippy and 1,834 tests with 45 ignored.
