# Writing a novel in QT

Open an existing local project. Press Ctrl/Cmd+K to find a Markdown file.
Choose **Compose** in the layout picker for a writing workspace. Ctrl/Cmd+1
takes you to Navigator and Ctrl/Cmd+2 returns to the editor. **New draft**
creates a plain Markdown file. Local Markdown drafts autosave after a pause
when Autosave is on. Ctrl/Cmd+S saves immediately. Editing and switching
layouts require no book, package or manuscript index.

## Organize existing files

1. Select **Add writing tools…** on an unlinked Markdown document, or open
   **qt → Writing tools…**. Choose **Review bundled Novelist…**.
   Inspect its scripts, digest and grants. Choose **Activate Novelist for
   this project** to enable the reviewed archive and load it here.
2. Save a Markdown file. Choose **Add to manuscript** or right-click the
   file in Navigator. The original file stays in place. The first link creates
   a project-mode `novel.json` recording scene IDs, relative paths and order.
   QT also creates missing `style.md` and `story/notes.json` files.
3. Select a linked scene in the Navigator outline and assign a chapter.
   **New scene** creates another manuscript scene. Drag a chapter to
   move its scenes together. **Undo chapter move** reverses the move.
4. In **Manuscript**, inspect the selected scene and expand **Scene details**
   to edit its title, chapter, viewpoint, day, location, status or summary.
   **Find or reorder scenes** provides Open and move controls even when
   Navigator is hidden. **Book settings** contains author and word targets.
5. Use **Versions** for snapshots and alternate drafts, **Research** for
   reports and **Publish** for Markdown, DOCX, EPUB or PDF. Save edits first.
   **Writing assistance** offers project writing prompts.

Use Companion chat to explicitly choose Fiction for a plain project.
The fiction assistant uses supplied excerpts and has no project tools.
Managed manuscripts keep their read-only manuscript assistant. Changing
layouts or disabling Novelist cannot widen that scope.

## Review a passage

With Fiction or Manuscript assistance selected, highlight text in the editor.
Choose **Companion → Chat → Review selection…** to inspect the excerpt. **Prepare
review draft** puts that passage and an editable request in an empty composer.
This includes unsaved wording, up to 64 KiB. Nothing is sent until you send
the draft. Existing conversation history and the current tool policy apply.

## Learn from an author’s edits

Open a Markdown document and choose **Analyze writer style → Learn from
corrections · local**. This works in a plain project without a manuscript.

1. Select a passage and choose **Pin selection**, or choose **Pin whole
   draft**. The draft can include unsaved wording. Keep the editor tab
   open. You can close the Writer Style window while you work.
2. Edit the passage and save the document. For a pinned selection, leave
   all surrounding text unchanged. Reopen Writer Style, choose **Compare
   saved edit** and check [the word changes](workspace-examples/correction-diff.png).
3. Choose **Count these edits** to include them in the comparison. You
   can repeat this with other files. Replacing a file’s comparison removes
   its earlier contribution. Use **Clear comparisons** to discard the set.
4. For [a recurring edit](workspace-examples/correction-review.png), choose
   **Preserve** or **Avoid**, then write a preference in your own words.
   **Approve preference** adds that note and its evidence to the approved
   profile. Save or reload any other guidance edits first.
5. Expand the approved revision and use **Show passage** to revisit the
   accepted wording. If it has changed, review the new draft again.

The comparison looks for matching word edits, including repeated insertions
and deletions. It ignores whitespace-only edits. It cannot tell whether a
choice was intentional or should apply to other narrators. Pinned drafts
and changes stay in this session and are kept separate from model samples.
Only approved notes become guidance. The profile also stores local file
references, character ranges, counts and revision fingerprints.

## Find supporting passages with Story Memory

Open a Markdown file and choose **Prepare story context**. Novelist 1.6 opens
[Story Memory beside the editor](workspace-examples/memory-dock.png).
Drag the tab to move it. Reopen it under **Show panel → Story Memory** in the layout picker. A plain
folder can use the current selection or draft, local rules from `style.md`
and approved Writer Style guidance without creating a book.

1. Choose **Continue**, **Line edit** or **Continuity**. In a linear manuscript,
   choose which facts, summaries or approved examples to include. **Reader** is the default.
   Choose **Character** or **Narrator** and specify whose knowledge to use.
   For private world or author state, choose **Plan** and explicitly enable
   **Include private state**.
2. Type a phrase to find exact matches in earlier scenes. For related wording,
   enable [local semantic search](workbench-sdk.md#host-rendered-manuscript-contributions)
   and review the query, model and passages. Select **Approve local search**
   and tick the relevant results. Links open the original passages.
3. Review the budget and expand **Exact provider request**. Exclude any
   unwanted optional sections and refresh the preview. **Send reviewed context**
   sends this request in isolation. Suggestions stay separate from the draft.

For cited feedback, choose **Style** or **Pacing**. Both work on ordinary
Markdown. Neither automatically includes `style.md`, notebook facts or
private plans. Style can use approved examples and optional Writer Style
guidance. Pacing can use reader summaries. Both can search earlier reader
passages in a linear manuscript. Check each numbered section before sending.

Each suggestion quotes the working passage. If it cites another section,
QT checks the quotation and section number against the same preview.
Open the sections under the reply to inspect the sources. A changed source,
selection or task requires a fresh preview. Review the interpretation
yourself before editing the draft.

To maintain local summaries and examples, expand **Author library** in a
linear manuscript. Load the current revision, stage a summary or an exact
selection from a saved scene and approve the changes. The library records
the sources and an optional later reveal boundary. If a source changes,
the affected entry drops out of previews. Use **Reader preview** for branching
manuscripts.

Expand the source count below an entry and choose **Open** beside a scene
to [see the passage in the manuscript](workspace-examples/author-library-source.png).
For an example, QT selects the quoted words if the saved revision still matches.
If the scene changed, review its current wording before revising the entry.
Opening a source sends nothing to the assistant.

### Revise an approved summary or example

In **Story Memory → Author library**, load the saved entries. Changes to a source or a linked Reader decision can exclude an entry from context. Save or discard other staged changes before choosing **Revise**.

For a summary, check the saved source excerpts and edit the summary. For an example, open the original scene, save your edits and select the exact replacement words before choosing **Revise**. Under **Depends on reader decisions**, replace stale links with current approvals. Current links stay attached. The original scenes and reveal stay fixed.

Choose **Review replacement** to compare both versions. **Back to draft** lets you make corrections or discard the draft. **Approve replacement** saves the change and moves the prior version into **Earlier approvals**. Those versions are private and cannot enter a new request. Reload after another window changes the library.

### Save a task preview

After reviewing a Story Memory preview, choose **Save preview**. QT
remembers your source choices for this file, selection, task, viewpoint
and saved route. Saving again replaces that combination. Save the draft
itself separately. QT stores fingerprints and numbered source choices,
so it cannot recover lost text.

To return after restarting, open the same Markdown file, select the same
passage and choose the original task, viewpoint, route, search, source
settings and model. Select **Reopen saved preview**. Review the rebuilt
sections and exact request. Only **Send reviewed context** sends them.
If the evidence changed, prepare a fresh preview and review it before
saving again. Live reader visits and semantic search results stay in the
current session.

### Check saved tasks across the project

Open **Story Memory → Saved tasks · project → Check saved inputs**.
Changed files appear first. Select a document link to open it in the
editor. A changed input means the task deserves another look. A shared
file such as the notebook may have changed outside this task’s scope.
Use **Reopen saved preview** to check the exact evidence before sending.

The report compares saved files at scan time. Run the check again after
edits. An unavailable input may have moved or be outside the editor’s
file list. Older previews still reopen individually. Save them again to
include them in the report.

### Write from a saved reader route

In **Manuscript → Reader preview**, follow the choices to the scene you
want to work on. Name and save the route. Open that scene’s Markdown,
choose **Prepare story context → List routes** and select the checkpoint.
Only routes ending at the active scene appear. If the visit shows alternate
prose, review it in Reader preview. To use the Markdown editor, choose an
arrival that shows the original passage.

The preview pairs your selection or working draft with up to eight earlier
passages, most recent first. Each excerpt covers at most 700 characters.
Search earlier visits to find a particular phrase. On a loop, the same
words can lead to different decisions. Each occurrence has its own visit
number and exclusion control. You can open or expand eligible Markdown
sources. An alternate passage appears as rendered, without a link to the
other version.

For a second opinion, open **Ask about missing context** in a Reader
preview. Inspect **Exact evidence request** before choosing **Send evidence
check**. This sends the current preview and a numbered list of possible
sources to the selected model. The model can request one source. Review
the new text, its cost and **Exact revised request**. Choose **Keep original**
or **Use expanded preview**. Either way, only **Send reviewed context**
starts the writing task. You can skip the check and expand sources locally.

To see how the reader reached a search result, open that visit and
choose **Preview incoming choice**. The [expanded preview](workspace-examples/incoming-choice.png)
shows the choice taken and the final 700 characters or fewer of the
preceding visit. Check the revised budget and text before sending.
The action appears on a single reader path when that earlier visit is
missing from the preview. It respects exclusions and skips the active
file. Shared paths and character viewpoints keep their own disclosure
rules and omit this action.

Turn on **Disclosed facts** to include reader knowledge from completed
visits. Style and Pacing omit these facts. Check **Exact provider request**
before sending. Reader scope excludes private plans, character knowledge,
author rules, Writer Style and the linear library.

For related wording, enter a query in **Search earlier visits**, turn on
**Semantic search** and choose **Review search sources**. Check the
[eligible visits](workspace-examples/route-search-sources.png) before
approving local ranking. A rendered variant has no link to the original
Markdown. Comparing two arrivals limits the search to identical prior
renderings on both paths. Select the lines you want and check the
[exact request](workspace-examples/route-search-preview.png). Exact
matches can appear separately. The index lasts for this task only.

Changing the scene clears the route choice. If a route is stale, replay
the story and save a new checkpoint.

### Compare two arrivals without saving the current visit

Open the Markdown scene currently shown in Reader preview. Choose
**Current reader visit** in Story Memory to use that path without saving
a checkpoint. Choose **List routes → Evidence → Shared with** and select
a saved route ending at the same scene. You can also start with a saved
route and compare it with another.

The shared preview includes your working text and up to eight earlier
passages rendered identically on both paths. Each appears once, in scene
order, without choice labels. Turn on **Disclosed facts** to include
common knowledge. Open **Path differences · author only** to inspect
facts unique to each arrival. These stay out of the provider request.
[See the comparison](workspace-examples/shared-arrival.png).

Moving the live reader invalidates a preview that uses its visit, even
while a reply is pending. Open the new scene or select a saved route
and prepare a fresh preview.

### Write from one character’s viewpoint

Choose a saved route or **Current reader visit**, then select **Continue**,
**Line edit** or **Continuity**. Select **Character** and enter a name
or an `@ID` from the notebook. Use the ID when two characters share a name.
The working selection or draft is always included. Review it for spoilers.

Turn on **Disclosed facts** to include approved knowledge attributed to
that character on earlier visits. Comparing two arrivals keeps only facts
the character knows on both. Changing routes resets the facts checkbox.
Reader passages, choice labels and adjacent prose stay out of this request.
[See Kit’s shared context](workspace-examples/character-arrival.png).

## Review changes to story state

In a linear manuscript, select text in a saved scene. In Story Memory, expand
**State changes · author review**, choose **Load state changes**, then
**Extract from selection**. QT copies your selection into an editable proposal.
Name the property, edit the value and set the story day. Choose who knows it
and the first scene where they can know it. For example, a ship might arrive
on day two while readers learn of it only in chapter five.

Choose **Stage for review**. [Review the source and previous value](workspace-examples/ledger-author.png)
before approving or dismissing. **Undo decision** returns the proposal to review.
The author can inspect private changes here. A [reader request](workspace-examples/ledger-disclosure.png)
can include approved reader state only once both the story day and reveal
boundary allow it. Changes to the source or reveal scene can make a proposal
and its successors stale. Review the current passage and stage a fresh change.

**Manuscript → Versions** saves the ledger and example library with the
manuscript. Alternates have independent copies. Restoring an older snapshot
without these records keeps the newer records in the recovery copy and clears
them from active use. If a restore stops midway, open **Versions** and check
the backup ID before choosing **Recover interrupted restore**. Resolve open
editor changes first. Opening a project never starts recovery automatically.

## Maintain the story bible

If your project uses an older digest, review the bundled Novelist package under
**qt → Writing tools…** and activate the new digest first.

1. Save changes and open a scene. Choose **Manuscript → Story bible → Load story bible**.
2. Use **New entry** for a character, location, object, organisation or world
   entry. Give it a stable ID such as `kit`. Pick a source scene for the entry.
3. Select the entry to edit its profile, follow sources or add relationships.
   Review proposed links individually. **Add note** records facts, beliefs or
   secrets. Use IDs such as `@kit` in **Known by** and check **Approve this note**
   only when ready to include it in knowledge queries.
4. Select a character and choose **What does … know?** to see approved knowledge
   through the selected scene, including links to evidence. **All author notes**
   shows the full notebook for this entry. **Check continuity** uses the selected
   scene as its inclusive boundary.

If the JSON changes on disk, reload it before trying to save again. Reloading
discards the open form. Copy any pending edits you want to keep first.

## Compare editions and review feedback

In **Manuscript → Editions**, use a stable story ID for each release. Export to
a new folder such as `reader-v1` within the project. The parent folder must
already exist. Keep each exported edition unchanged. Use **Compare** to
inspect two edition folders from the same story.

Under **Feedback**, supply the story ID, original edition folder and a
project-relative feedback JSON path. Import checks the revision and exact
quote. **Refresh inbox** rechecks comments against the current saved scenes.
Open the source before marking a comment addressed or dismissing it. A
changed scene or comment requires another refresh. Decisions stay in
`.qt/editorial-feedback.json` and do not modify the manuscript.

## Try a branch and review a route

1. Save the manuscript. **Manuscript → Reader preview → Start preview**
   follows chapter order while the manuscript is linear. Restart preview
   to pick up saved changes.
2. To create choices, open **Branches → Load branches**. Select an entry
   scene and choose **Start branching from this scene**. Choose the source,
   label and destination for each choice. Add optional discovery conditions,
   flag changes or relationship rules. Mark ending scenes explicitly.
   Changing routes leaves the Navigator order alone.
3. In **Reader preview**, follow choices or go Back. **Save route** names a
   checkpoint. **Resume** replays the path against the saved book. Use the
   viewpoint controls to inspect what the reader or a character knows.
4. For AI feedback on the path, choose a review mode and **Preview request**.
   Inspect the system instructions and visited passages before choosing
   **Send review**. Only this explicit request goes to the displayed model.
   It has no conversation history, notebook, unvisited scenes or tools.
   Suggestions leave the prose unchanged. If the source changes, restart
   preview before requesting another review.

## Publish an interactive story

Use **Editions** for a reader package and feedback. **Interactive publishing**
offers an offline HTML reader, a saved route as Markdown, a private author
bible, static Twee export and Twine 2 HTML or Twee 3 import. Use new destinations inside the
project. A route includes repeated visits. Keep the author bible private.
Exporting it may assign missing IDs to legacy notebook entries. Import reads
the story as data and creates a separate folder without executing its scripts.

### Export an editable Twee story

In **Manuscript → Interactive publishing → Export Twee**, enter a unique,
stable story ID and a new project-relative `.twee` path. Reuse the ID for
later editions of the same story. It determines the story’s IFID. Choose
**Export Twee source**. [See the publishing panel](workspace-examples/twee-source.png).

QT exports the saved reader text, title, starting passage and static
choices, including loops. Give each scene a unique plain title and mark
passages without choices as endings. A linear manuscript gets Continue
links. The file is editable source for a story format you choose separately.
It omits author metadata, notebooks, route saves, profiles and review history.
QT import normalizes line endings, removes boundary blank lines and adds
a final newline. Keep the manuscript as the original.

Guarded choices, discoveries, relationship changes and alternate prose
require **Offline reader** or a reader package. The export reports affected
scene IDs and choice numbers before writing. It also refuses ambiguous
links, passage headers, common macro syntax and reserved titles. Review
how your chosen story format interprets formatting before distribution.

## Arrange the workspace

Compose places Navigator beside the editor with Companion and Manuscript on the
right. Focus a scene in Navigator or **Find or reorder scenes** and press
Alt+↑ or Alt+↓ to move it. Ctrl/Cmd+2 returns to the draft.

With Novel active and Novelist enabled, new **Plan** layouts put Corkboard
and Timeline above the draft. Double-click a scene to open its source.
**Research** shows story relationships, **Review** adds a read-only Reference
pane and **Focus** keeps the editor alone. Previously saved arrangements stay
in place until reset. Drag tabs together or to an edge, and drag dividers to resize. Use
**Reset layout** in the layout picker to restore the current preset. The Combined layout
can display the story graph alongside other registered views. F9 opens the
current document and F10 focuses the selected passage.

After disabling or revoking the [package](workbench-sdk.md), use **Reload
project packages**. Existing pane positions are reserved and the Markdown
editor stays active. Reactivating the package restores its tools. Neither
operation deletes manuscript files or history.

## Earlier workshop reference

The sections below describe the earlier workshop and the underlying library.
The current desktop steps above take precedence. Some historical controls,
including feedback export, are unavailable in this interface. See [the migration checklist](../PLAN.md#e6--migrate-novel-tools-to-the-package-system).

## Working with the assistant

Write preferences and examples in **Voice & style**. Select prose and choose
**Writing assistant**. With no selection, qt attaches the whole buffer, up to
64 KiB. The composer opens with an editable request, the current scene details
and the excerpt. Check the attachments before sending. Model requests go to
your selected provider. Choose a local model for private processing.

In an existing project, choose **Novel menu → Install missing writing prompts**
to add slash commands without replacing custom templates. Standalone books
include these templates automatically. They cover brainstorming, scene outlining,
drafting, collaboration, developmental critique, line editing, proofreading,
continuity, beta reading, recaps, character analysis, pacing and plot holes.
For example, try `/critique manuscript/scene-001.md` or `/recap scene-001`.
The same project can be used from its directory with
`qt-cli -p "Which approved facts does Ava know through scene-003?"`.

The novel profile gives the model one read-only tool, `manuscript`. It can
retrieve saved scenes, style, an outline and story reports. It cannot edit
files. A custom system prompt still takes precedence. Explicit user shell
commands, installed extensions and external providers are separate from this
model tool restriction.

For a line edit or proofread, ask for just the replacement prose. Select the
matching text and choose **Review reply**. This compares the latest assistant
reply with the current selection, or the entire scene when nothing is selected.
**Accept** and **Reject** work from the end toward the beginning so earlier
positions remain stable. Accepted changes are ordinary unsaved edits, with
editor undo. Editing the underlying passage during review invalidates the
remaining suggestions. Stop review before starting another comparison.

## Story bible and planning

### Entries and relationships

Open a saved scene and select a passage to use as evidence. From **Novel menu**,
choose **Add bible entry**, then pick character, location, object, organisation
or world. Give the entry a short, unique ID such as `ada` and a display name
such as “Ada Bell”. IDs use ASCII letters, digits, hyphens and underscores.
The description and quotation are optional. The current scene is the source.

Create an object with ID `desk`. Choose **Add relationship** and enter `ada`,
`owns` and `desk` in order. Open **Story bible** and click Ada to see her
profile, linked facts and outgoing relationship. Click the desk on that
relationship to follow it to the desk's profile, where the same link is
incoming. Use **Story bible** above the profile to return to the directory.
**Full story bible report** opens the text version with source quotations.

Choose **Edit profile** to change a name or description while keeping its ID.
**Edit relationship** changes either endpoint or the label. Evidence stays
attached. The original notebook must still match the version you reviewed.
If another editor changed it, choose **Refresh** and review the latest version
before trying again.

### Reviewing relationships

New links and older links with no review status are proposals. Choose **Review
relationships** from the Novel menu or the bible toolbar. Check both endpoints,
the source scene and the quotation, then **Approve** or **Reject**. The queue
shows pending links only. Both decisions remain visible on the profiles.
**Return to review** reopens a decision. Changing either endpoint or the label
also returns the link to review. Approving a relationship never approves a
fact or grants knowledge to a character.

Use **Rename bible entry** with the original ID to change its display name.
This is a global editorial correction, including in earlier reports. Record
in-story name changes as sourced facts. In **Record a truth/fact, belief, or secret**, enter `@desk`
as the subject and `@ada` in **Known by** to keep both links through
renames. **Known by** accepts IDs for characters only.
Use `@ada` in profile and knowledge lookups to distinguish characters who
share a display name. Route reports require an ID when a character name
matches multiple profiles. Plain names are still accepted and stay as written,
including in old notes, scene metadata and prose. A scene cutoff hides
links until their source and both entries are visible.

The optional `entities` and `relationships` arrays live in `story/notes.json`.
Linked facts store `subject_id` and knowledge records store `character_id`.
Keep IDs stable when editing JSON. Snapshots and alternate drafts include
the notebook. Publishing the manuscript leaves it out.

### Facts and reports

1. Select evidence and choose **Record a truth/fact, belief, or secret**. For example, set the
   subject to Elara, the attribute to eye colour and the claim to green.
   Enter comma-separated characters who learn it in this scene.
2. Use **Review and approve story records** to approve, reject or reopen
   a proposal. **Character profile** groups facts and viewpoint scenes.
   **Character knowledge through current scene** only reports
   approved claims explicitly known by the character within that horizon.
   A fact about Elara need not be known by Elara.
3. Use **Add a scene plan** for future ideas. Add beats under the same arc
   name to build a character arc. Open a plot thread and later resolve it
   by entering the same name with state `resolved`.
4. **Check continuity** compares approved claims with the same subject and
   attribute, highlights backwards story days and lists open threads. Treat
   flags as prompts for review. Flashbacks and changes over time can be
   intentional. The local checks use recorded facts. For interpretation of
   prose, use the continuity assistant.
5. Under **Manuscript tools → Research**, choose **search**, enter a word or
   phrase and choose **Run report** to find saved passages and notes. Results
   distinguish truths, beliefs and secrets and show each note’s approval state.
   Choose **timeline** for scenes by day or **pacing** for relative scene lengths.

**Story notes** opens `story/notes.json`, which includes examples of each
record shape in `_schema`. Use it for detailed edits, such as adding a later
`known_by` entry to an earlier fact. Scene summaries, approved facts and plans
remain author-controlled. Assistant replies and compacted conversations do
not automatically become story data. A scene cutoff limits a particular
lookup. Ordinary chat can still include earlier messages and other project data.

## Import from Twine

### Edit and play SugarCube 2

Activate Novelist and open **Manuscript → SugarCube 2** in a local
project. Enter a project-relative path to a saved `.twee`, `.tw` or published
HTML file and choose **Open story**. No manuscript index is required.

For one story split across files, choose **Combine Twee files**. Select
files from Navigator or enter their project-relative paths. Use **Up** and
**Down** to set the [source order](workspace-examples/sugarcube-parts.png).
Include one StoryTitle and one StoryData across the whole list. Choose
**Open combined story** to edit. Each passage shows its source file.
**Reimport changes** compares the same files in order. **Export Twee**
writes a single new file. The original files stay separate and unchanged.

For a library exported with Twine’s **Archive** command, enter its HTML
path and choose **Browse Twine archive**. Check the title, format and IFID
in the [story list](workspace-examples/sugarcube-archive.png), then choose
**Open this story**. Only that story enters the draft. If the library changes
while you work, use **Reimport changes** to compare the same IFID again.
The order of the stories can change.

Choose **Check compatibility** to inspect the current draft without playing it.
The list shows story-wide problems and links to affected passages and
choices. Select a link to highlight the faulty expression, such as a missing
destination or an assignment. If a condition fails validation, check both
branches. Fix structural errors first, then run the check again to reveal
any issues the parser could not reach. The source stays on disk unchanged. Use **Review theme** to
verify local images separately.

Choose a passage and select **Edit story state**. In StoryInit, set the
starting flags and counters. In a playable passage, adjust a condition or
the value a choice sets or adds when clicked. Line numbers refer to that
passage. For [ordered branches](novelist-sugarcube-roundtrip.md#ordered-conditional-branches),
the first true **If** or **Else if** wins. For example, changing **$coins above**
from 2 to 1 makes a choice available at two coins if its other conditions
also hold. **Reset** undoes a pending value and **Cancel** leaves the draft
untouched. **Apply to draft** updates the [corresponding source tokens](novelist-sugarcube-roundtrip.md#edit-story-state).
Use the source editor to add new variables, conditions or effects.
For a temporary override, use **Test from here** on the map instead.

To reuse prose or choices, create a passage such as **Gate choices** and
put `<<include "Gate choices">>` where they should appear. Edit the shared
passage to change all its uses. The reader stays in the calling passage
until they follow a link. Renaming the shared passage on the map updates
its [quoted references](novelist-sugarcube-roundtrip.md#shared-passages).
Avoid including a passage from itself, even through another passage.

**Check and play** starts at the
declared entry. Follow choices, inspect variables, go Back or Restart.
**Save position** keeps one temporary checkpoint for **Resume** during
this preview. **Edit source** returns to the passage editor. Changing the
source clears the checkpoint.

To bring in another revision, open **Reimport changes**, enter its path and
choose **Compare with draft**. If a passage changed names, select its new
name and check both excerpts. Leave unrelated passages at **No match**.
Choose **Review changes**, resolve any conflicting prose, then **Apply to draft**.
[Confirmed names](novelist-sugarcube-roundtrip.md#confirm-external-renames)
stay linked when you recover this draft. Cancel keeps your edits.

**Export Twee** writes a new project file and keeps your original inputs.
If you edit the exported copy in Twine, choose **Reimport changes → Compare
against last Twee export** and enter the returned file’s path. The [three-way
review](workspace-examples/sugarcube-export-base.png) shows the exported
text alongside your later draft and incoming changes. Applying the review
makes the returned file the new source.

QT keeps one private recovery copy per project. Wait for **Recovery copy
saved locally** before quitting. On restart, open **SugarCube 2 → Recover
draft**. If a source changed or disappeared, restore it or compare the new
revision before exporting. Closing the story clears recovery. Closing QT
with the story open keeps the last saved copy. Playtest positions and
unconfirmed decisions are temporary. If recovery is unavailable, export
your work before closing. [Recovery details](novelist-sugarcube-roundtrip.md#recover-a-story-and-review-a-returned-export)

This preview supports the [tested SugarCube 2.37.3 subset](novelist-sugarcube-roundtrip.md#native-preview-boundary).
It never executes imported JavaScript. If the preview reports an unsupported
guard or effect, inspect its passage before exporting. Published HTML is
converted from its story data. The runtime itself stays out of the Twee file.

### Convert to static Markdown

For a manuscript, open **Manuscript → Interactive publishing → Static Twine import**.
Choose one published Twine 2 HTML story or a single UTF-8 Twee 3 source
inside the project. Enter a new project-relative folder for the conversion.
The source file stays unchanged.

Each passage becomes a Markdown scene. qt maps the declared start passage to
the graph entry, and converts static links such as `[[Dock]]`, `[[Go->Dock]]`,
`[[Dock<-Go]]` and `[[Go|Dock]]` to choices. Standalone links become buttons
in preview. Inline links keep their labels in the prose. Check the entry
before reading, especially when the original has no start passage.

Read `research/import-report.md` for warnings. The importer skips passages
tagged `script`, `stylesheet`, `Twine.private` or `Twine.system` in both
HTML and Twee files. This is a prose and static link import. Story formats, scripts, styles, media and macro behaviour do not run.
Check `research/import-report.md` for affected passages. A guarded link
can appear unconditionally. Recreate its conditions, assignments and
link effects in **Branches** before publishing.
Macro text may remain in the manuscript and conditional links can appear as
unconditional choices. Review those passages before publishing. For an archive,
first export the selected SugarCube story to a new Twee file in Compose.
Use that file for static conversion.

## Branching scenes

Choose **Novel menu → Story graph** or **Story graph** above the corkboard.
Use **Corkboard** to switch back. Reordering a manuscript and following a route
are independent operations.

- Choose **Set entry** on the starting scene. Use **+ Choice** on another card
  or the same card, select a destination, then enter a unique label for that
  scene. **End here** marks a stopping point. Remove outgoing choices first.
- Click a choice label to bring its destination into view. Click a scene title
  to open its prose. **Find scene** jumps to a card by title or ID.
- Choose **Edit** beside a connection to change its destination, label or
  requirements, or remove it. Confirm the existing destination to keep it.
- Check card warnings and **Diagnostics** for missing destinations, unreachable
  scenes and unintended dead ends. Multiple paths can rejoin. Loops are allowed.
  If another editor changes the graph, choose **Refresh** before editing again.

**Novel menu → Story graph actions** also offers commands for the open scene.
The first graph edit creates `story/structure.json`. Viewing a linear book leaves
it unchanged. Snapshots and alternate drafts include the graph. Publishing
with **Publish manuscript** uses the order in `novel.json` across all routes.

### Conditional choices

On the scene where the reader finds a key, click **Gives** and enter
`gate-key`. On the scene with the locked gate, add or edit the choice to
open it. Enter `gate-key` in **Requires**. Both fields take comma-separated,
case-sensitive IDs. Clear a field to remove its rules.

A scene grants its discoveries on arrival. Choices test all three conditions
before applying any changes.

- **Requires** checks that every listed flag is present. **Forbids** checks
  that every listed flag is absent.
- **Needs relation** checks directed relationships. Enter `mara>jo=trust`
  to check Mara’s trust in Jo. Jo’s view of Mara is independent. Use
  `mara>jo=` to require an unset relationship.
- **Grant** and **Remove** change flags when the reader takes the choice.
  **Set relation** sets or replaces a state, or clears it with `mara>jo=`.
  The destination then grants its discoveries, including on repeat visits.

For example, a choice to share evidence might grant `copy` and set
`mara>jo=trust`. A later choice to testify could require both. A different
choice leading to the same scene can leave testimony unavailable.

**Back** undoes the last decision and arrival. **Restart** begins with only
the entry scene’s discoveries. Preview, saved-route validation, continuity
comparisons and offline HTML follow the same rules. **Diagnostics** reports
unavailable choices, scenes cut off by rules and an example path to each
scene where all exits can lock. If the search exceeds its limit, qt reports
incomplete analysis and skips claims that depend on a complete search.

In `story/structure.json`, `discoveries` maps scene IDs to lists of IDs.
A choice can carry a `requires` list and a `rules` object. Its `forbids`,
`grant` and `remove` fields are lists. The `requires_relationships` and
`relationships` maps use keys like `mara>jo` and string values like `trust`
or the empty string. All these IDs and states are public navigation data.
Use neutral names if spoilers matter. They are independent of private
notebook records. No story scripts are evaluated.

## Reader preview

Save edits, then choose **Preview** above the graph or **Novel menu → Reader
preview**. Reading starts at the graph entry or the first scene of a linear
book. Click choices to advance. **Back** retraces the actual path through
loops, and **Restart** returns to the beginning. A broken link or unfinished
branch leaves navigation available. **Back to draft** closes the preview.

Preview uses a read-only snapshot of saved prose. Reopen it to see later
changes. **Save route** gives your current path a unique name. Each save is a
separate checkpoint. Choose **Resume route** in preview or **Novel menu → Resume
reading route** to load the latest saved prose and restore the full Back history.
Unsaved progress ends when you close or replace the preview.

The project keeps names, starting scenes, reading modes and ordered choices in
`.qt/reading-routes.json`. These stay outside snapshots, alternate drafts and
publication. Saving and resuming check the entry and every traversed link.
Changing a label or destination, removing a visited scene or moving a scene in
the linear path can invalidate a checkpoint. On failure qt keeps the checkpoint
and open preview intact. Restore the link or start a fresh preview and save
under a new name. Editing prose or changing unvisited branches is fine.

### Conditional prose

A scene can have one alternate passage. For example, the reader who heard
the harbour bell might recognise the sound of a lantern chain. The cliff
path can keep the original Markdown.

1. Reach the shared scene in **Manuscript → Reader preview**. Save a named
   route there. Return by another path where the reader has a different
   discovery, such as `bell`.
2. Choose **Conditional prose · author → Add variant**. Enter the discovery
   ID and edit the complete alternate passage. Each passage can be up to
   128 KiB. The editor starts with a copy of the saved Markdown.
3. Choose **List saved routes**, then **Preview with** the first route.
   Check the full passage shown for each path. Only one path may have the
   discovery. Choose **Approve both passages** to save, or return to the draft.
4. Use **Review or edit variant** to revise or remove the alternate. A change
   to the original passage, discovery ID, approved text or route rules requires
   a fresh review before interactive publication. Restart preview after
   external edits. Reordering the same choices preserves approval.

After editing branches, use **Branches → Reload branches** and check
**Diagnostics**. A blocked exit can include a path starting at the entry
and naming each choice that leads to it. If a discovery is always present or always absent at a
scene, the report names the unreachable passage and gives a path to the
other one. An incomplete search leaves the question open.

Approval stores the alternate in `story/structure.json`. The original file
stays intact. The reader checks the flag after the incoming choice and this
scene’s discoveries, including on every return visit. Opening the source
still goes to the original Markdown. A route review uses the passage read
on each visit. To revise an alternate, edit it in Conditional prose.
A single-route Markdown export follows the chosen path. Linear manuscript
exports use the original files. **Both passages and the flag are public**
in the offline HTML and reader package. Keep private guidance in passage
contracts.

### Reader playtests

Save the manuscript and any passage contracts. In **Reader preview**, expand
**Playtests · author**, choose a visit limit (1–512) and select **Run playtests**.
Each run starts at the opening. **First** and **Last** follow the first and last
available choices. **Explore** prefers an unvisited destination and otherwise
takes the first available choice. These three samples can miss reachable paths.

Select a run to inspect its first flagged visit or, if there are none, its last
visit. **Earlier** and **Later** step through the prose and choices readers saw.
**Next flagged visit** cycles through contract failures. A flag discovered on
arrival can satisfy an outcome but cannot satisfy an entry requirement on that
same visit. A later return can pass. Guidance-only contracts have no automatic
assertions.

**Flag history** traces each failed expectation to the visit where the
flag was discovered, granted or lost. A missing flag may never have been
gained on this path. The same evidence appears in the manual contract
inspector. A rule can check a torch flag or a secret discovery, but it
cannot infer a character’s possessions or knowledge from prose.

Identical nonblank passages and a decrease in saved story day appear as
review cues. Check whether a repeated beat, a flashback or a default day
of zero explains them. These cues do not count as failed contracts.
Narrative review checks the quoted passages against the selected route.
The author judges the interpretation.

The inspector distinguishes endings, locked exits, dead ends, broken links,
stale conditional prose and repeated navigation states. A visit or work limit
leaves a partial result. Runs use saved material, stay in memory and make no
model requests. Your open route and saved checkpoints stay in place. Rerun
after changes, restarting preview if the manuscript has changed.

#### Path coverage

After a run, expand **Path coverage**. The counts combine all three runs.
A choice counts when taken, and an ending counts when the reader stops
there. Repeated visits count once. Use **Previous** and **Next** to inspect
missed scenes, endings and choices.

A separate search follows discoveries, removals and relationship changes
from the opening. A reachable gap shows a short route you can try in the
reader. The numbers refer to the original choice order, including choices
hidden by locks. A linear manuscript uses **Continue** between scenes.

**Unreachable under current rules** means the search finished without
finding a route. A broken link, stale conditional passage or exhausted search
budget leaves reachability unknown. The visit limit applies to the three
playthroughs independently of this search. Very long routes and large lists
of gaps can be omitted while counts remain available. Even full counts
cannot guarantee every combination of story state was tested.

#### Try a model reader

In **Reader preview**, go to a passage or resume a checkpoint. Open
**Model reader · author** and choose **Preview reader turn**. Inspect the
exact user and system messages and check the provider and model before
choosing **Send turn**. Each send shares the visited prose, including the
versions actually seen on repeated visits, previous selections and the
choices now available. Use a local provider for private processing.

QT accepts a reaction only when it quotes the current visit and chooses
an available option, or returns no choice at a stop. The citation check
cannot establish that the reaction is accurate. **Preview next turn** follows
that choice in a separate playthrough. Each new turn requires another send.
Earlier reactions stay in the inspector and are excluded from later requests.
The live reading position and saved routes stay unchanged.

**Clear playthrough** discards the local reactions. Changing the live route
or restarting preview also clears them. The reader stops at 64 visits or
32 KiB of serialized story input. Shorten the route if needed. If the saved
manuscript changes, restart preview before continuing.

### Story threads

In **Manuscript → Reader preview**, reach the scene where a question,
promise or piece of foreshadowing first appears. Open **Story threads ·
author → Inspect threads → New thread**. Enter a title and optionally
describe the audience, planned payoff and dependencies. Choose **Open
thread** to save the setup privately. Audience and dependencies are
planning notes. They do not grant disclosure or control choices.

For a linear manuscript with Story Context enabled, choose **Link a
reader decision…** when creating a thread. The picker shows approved
Reader decisions revealed by this visit. A [linked thread](workspace-examples/thread-decision.png)
retains the exact approval you selected. After an earlier edit, restart
Reader preview and inspect the thread again. If a decision or its
supporting evidence changed, the [original plan stays visible as
history](workspace-examples/thread-decision-stale.png). Review **Story
Memory → State changes → History → Compare saved state** to find
[affected threads](workspace-examples/thread-decision-impact.png).
To reconnect the thread, return to its setup visit and choose **Review
replacement**. Select an approved Reader decision and check the
[replacement revision](workspace-examples/thread-relink.png). Even a
second approval of the same decision has a distinct revision. Choose
**Confirm new link** or **Cancel edit**. If no eligible decision is
available, approve one in Story Memory and reload threads.

**Decision history** shows the old and current revisions. Hover over a
revision to inspect its full identifier. [Review existing beats](workspace-examples/thread-beat-review.png)
at their original visits. Choose **Confirm passage and beats** only if
they still apply. Each visit needs its own review before its beats count
under the new decision.

Follow a choice, then select **Inspect threads** at the new visit. Use
**Record a beat** to describe what changed. Choose **Open** for progress
or revival, **Dormant** to set the thread aside or **Resolved** for a
payoff. Choose **Save beat**. The history shows each beat in reading
order. A setup at the opening follows every branch. A resolution after
a fork belongs only to paths that share those choices. Even a return to
the same scene counts as a new visit.

For a branching story, follow the choice you want to develop. Choose
**Inspect threads → Track this choice**. Check the source, destination
and current rule effects. Enter a promise, its planned payoff and at least
one immediate, delayed, emotional or thematic consequence. Choose **Save
choice plan**. Record later beats on the route where they happen. At an
ending the inspector counts open and dormant choice plans still awaiting
a payoff. Historical plans appear separately until confirmed.

Changes to prose or traversed rules can leave a beat historical. Return
to the indicated visit, review the revised material and choose **Confirm
passage and beats** if the thread still applies. Recheck any later
affected visits separately. Renamed or removed choices can leave old
paths inaccessible. Restore the earlier manuscript version to inspect
those paths.

Existing notebook threads appear separately by scene when their setup has
been visited. Private plans and beats stay out of the notebook, reader
editions and model reader turns. They travel with manuscript snapshots
and alternates. Finish or cancel an edit before navigating away.

### Plan with private route sources

In **Story Memory**, select a saved route or the current reader visit.
Choose **Plan → Preview story context**. The request starts with the
working passage. With a selection or unsaved rewrite, only visits before
this arrival can supply planning material.

Use **Private sources** to inspect a thread or a relationship change.
A thread includes its status, latest beat and any recorded payoff,
dependencies, audience and choice consequences. A relationship shows
the directed change at one visit. **Add to preview** places that item
in a numbered section and updates the estimated size. **Remove from
preview** keeps the other selections. Check **Exact provider request**
before sending. **Send reviewed context** shares the selected private
material with the displayed model.

The [planning preview](workspace-examples/private-route-plan.png)
covers one path. It omits stale threads, legacy notebook threads and
changes from other branches. The picker lists up to 128 recent
relationship changes. Reader, Character and shared paths cannot add
these sources.

### Route facts

Open a branching manuscript in **Reader preview** and follow a path to
the passage that establishes a fact. Choose **Route fact · author → Add
route fact**. Enter a discovery ID from the graph and choose **Present**
or **Absent**. Use **Add condition** for up to three other discoveries.
All must match at the source and again at the reveal. For example, a clue
might require that the bell was heard and the gull was absent.
Enter the subject and claim. Select Reader, name the
characters who learn it, or do both. Use `@ID` for a linked character.
**Reader learns** and **Characters learn** default to the current scene.
Choose a different scene for either audience to delay the reveal. A visit
before the source does not count. The audience needs to reach that scene
again after the source while the condition holds.
Check the scene, condition and recipients in **Review fact** before
choosing **Approve fact**. Approval adds a sourced entry to
`story/notes.json` and leaves the manuscript intact.

Under **Viewpoint and review**, leave the name blank for the reader or
enter a character. Choose **Show viewpoint**. A route must encounter the
cited rendering and the reveal under the specified condition. Removing a
discovery later leaves an **Earlier disclosure** in that viewpoint.
Going Back before the reveal removes the disclosure from that path.
If the saved source changes, review it again before relying on the fact.

**Compare paths · author** can show other arrivals. Only the selected
viewpoint goes into its continuity review. Use **Exact provider request**
to inspect it. Approval and local inspection send nothing. Reports without
a route omit conditional facts. The raw notebook and author views can
contain spoilers.

### Route continuity

Record a claim in its source scene. Use `fact` for an established truth,
`belief` for what someone believes, or `secret` for a hidden truth. Approval
of a belief establishes that it is held. The continuity checker excludes
beliefs when looking for contradictory facts. A character can believe the
ferry has sunk while the reader knows it is still afloat.

**Known by** records characters who learn the claim in the source scene.
Leave it blank for a secret nobody has learned yet. To record a later
discovery, open the scene where it happens. Ctrl K finds a scene by title,
chapter, ID or file path. In **Manuscript tools → Story bible**, load the
story bible and expand **Author notes**. On the claim, choose **Reveal
to character** and pick the name and @ID, or **Reveal to reader here**.
These choices are independent. The notebook stores character events in `known_by` and
reader events in `reader_at`, an array of scene IDs. Each event applies only
on paths through that scene. Older records without reader events stay hidden
from the reader until explicitly revealed. Give a hand-written note a unique
`id` before using the reveal picker.

In **Reader preview → Viewpoint and review**, leave the character field blank
for the reader or enter a name or @ID, then choose **Show viewpoint**.

- **Reader discoveries** and **Character knowledge** require approved evidence
  and a discovery for that viewpoint on the current path. Sourced linked
  profiles must also be visible. **Back** removes events when their last
  visit leaves the route. **Show prose** returns to the same scene.
- Under **Compare paths · author**, **Current route evidence** includes
  approved claims with evidence on this path, even when undiscovered.
  **Discovery across all paths** includes spoilers from other branches.
  Always, Sometimes and Never describe what the selected reader or character
  can discover on routes from the entry to the current scene, including loops.
  Both reports stay local. Choose a saved route to compare two specific paths.
- Enter a question in **Ask about this viewpoint**. Choose **Preview question**
  and expand **Exact provider request**. **Send question** sends the question
  and the displayed reader or character report to the selected
  model in a fresh request without tools, chat history, scene prose, project
  instructions or author comparisons. qt rechecks the route and report
  before sending and after the reply. Each question stands alone. The answer stays in preview
  and disappears when you leave the report.
- With the question field empty, **Send review** sends the displayed evidence and
  the ordered scene IDs visited on this route to the selected model. qt
  checks each quoted claim against the displayed report and confirms the
  cited scene is listed as evidence for it. Each review runs in isolation
  with no tools or prior answers.
  Check the citations before acting on the advice. Leaving the report
  discards the review. The model cannot apply changes from this view.

### Author reviews of a reading route

Save the draft and open **Manuscript → Reader preview**. Follow the choices
you want to examine or resume a saved route. Expand **Viewpoint and review**
and select a focus under **Review visited prose**.

| Review | What to check |
| --- | --- |
| Branch | Whether each chosen decision has a clear consequence, including at joins and loops |
| Dialogue | Voice, attribution, subtext and what speakers could know |
| Mystery | Clue order, red herrings, fair deductions and the timing of reveals |
| Pacing | Tension, transitions, repeated beats and opportunities to cut or expand |
| Adaptation | How a screenplay could convey internal exposition and decisions through action, dialogue or sound |
| Continuity | Time, location, objects, knowledge and the consequences of earlier events |
| Style | Voice, rhythm and diction, including deliberate changes of narrator and tone |
| Narrative | Setups, unresolved threads, motivation, repeated beats and emotional consequences |

Choose **Preview request** to inspect the task and visited passages. Style
also offers **Local measurements · private** when the package provides
Writer Style. Compare sentence lengths, paragraphs and estimated dialogue
alongside POV and sample limitations. These measurements stay local.
Short passages and changes in narrator can produce large differences.

**Use Writer Style** explicitly includes approved Preserve and Avoid notes
for supported reviews. Check **Exact provider request** before choosing
**Send review**. Each request includes scene IDs, incoming selections,
ending markers and the rendered Markdown on this path. Repeat visits can
refer back to identical text. Other branches, notebook records, chat history,
model tools and earlier replies are excluded. Use the separate **Model
reader** for a first-time reader’s reaction without author metadata.

Requests over 128 KiB require a shorter path. QT rechecks the evidence
before sending and on return. For each of up to eight findings, QT verifies
that the scene matches the visit and the quoted passage occurs there.
Style and Narrative compare any two ordered visits when more than one
is available. A Style comparison using approved guidance must also quote
a Preserve or Avoid note. A malformed reply or invalid citation rejects
the whole response. The author decides whether the interpretation fits.

Review each finding separately. **Dismiss** removes just that finding without
writing anything. If the model suggested new wording, compare the cited text
with **Suggested replacement**. **Approve passage replacement** saves a version
before changing the unique matching passage on disk. Start preview again to
read the new draft. For a repeated quote or conditional passage, edit the
source directly.

Choose **Propose fact** or **Propose relationship** to write your own record
with the cited passage as evidence. Relationships use existing character IDs.
**Queue proposal** leaves the record pending for a separate decision in the
story bible. It does not approve the claim or edit the prose. A successful
write ends this review because the underlying evidence has changed.
Changing the review focus or moving to another visit also clears the results.

## Publishing a branching story

Enter a new filename or folder relative to the book, or an absolute path to
export elsewhere. Use an existing parent directory. Keep the private bible
outside any reader folder you plan to distribute.

### Offline interactive HTML

Choose **Novel menu → Export offline interactive HTML**, enter the story
ID and a new `.html` path. Share that single file. Open it locally in a
browser with JavaScript enabled. The player includes its styles, choices,
Back and Restart. It makes no network requests and forgets progress on
reload. It renders basic emphasis and scene breaks. Embedded HTML and
scripts in the prose are displayed as text.

Both HTML and the JSON package include all manifest scenes. Readers with
access to either file format can inspect other branches and rule IDs.
Review the public text before distribution.

### One route as Markdown

Follow choices in **Reader preview** or resume a saved route. Select
**Export route** and choose a new `.md` file. The result contains the
book title, author and saved scenes through the current page, in visit
order including repeats. Backtracked scenes, choice history, other
branches and continuity reports are omitted. qt rechecks the path and
refuses stale decisions and rejected scenes on that path.

### Portable reader package

In **Manuscript tools → Editions → Export**, enter a
stable story ID and a new folder under an existing directory. Relative paths
start at the project root. Keep the ID across editions and choose a new
folder for each export. Choose **Export reader edition**. QT reloads the result to verify it.

Schema 1 stores `reader-package.json` with `schema`, `story_id`, `title`,
optional `author`, ordered `scenes` (ID and title), `entry`, `choices` keyed by
source ID, and `endings`. Each choice has a `label` and a `to` scene ID. An
absent choices map or endings list is empty. Scene text is UTF-8 Markdown
in `manuscript/<id>.md`. IDs use 1–128 ASCII letters, digits, underscores or
hyphens. Linear books get explicit Continue links in manuscript order.

All manifest scenes are included, even unfinished and unreachable ones.
Review the prose and public titles before sharing. A scene marked
`Rejected` blocks export. The exporter leaves out the notebook, scene
summaries, research, chat, reading history and custom graph metadata.
Only the Markdown and manifest are needed to follow the links. Begin at
`entry`, read its Markdown and use each chosen destination to locate the
next file. Schema 2 adds scene discoveries and choice requirements. Schema 3
adds the choice `rules` object described under [Conditional choices](#conditional-choices).
Schema 4 adds an optional scene `variant` with a discovery `flag` and alternate
`markdown`. After applying arrival discoveries, show the alternate if its
flag is present, otherwise show the scene’s original Markdown. Recompute
the choice on Back and Restart. Both passages contribute to the revision.
Exports use the earliest schema that supports the story. Readers should
reject unsupported versions to avoid offering invalid choices.

### Compare reader editions

Each reader export includes `revision.txt`, a lowercase SHA-256 ID derived
from the public manifest values and all scene Markdown in order. An unchanged
re-export has the same ID. Changes to private notes or reading history have
no effect. qt recalculates the ID when checking feedback or comparing
editions, including older packages without this file. Preserve the original
package for each review round.

Choose **Manuscript tools → Editions → Compare** and enter the older and
newer package directories in that order. Both packages must use the same
story ID. Keep scene IDs stable across exports so qt can recognize a rename
and separately report changes to prose, ordering, choices, rules and endings.
Choices are matched by label within each scene. Changing a label appears as
a removal and an addition. The report leaves both editions untouched.

### Editorial feedback

1. Open the published folder as a project with Novelist enabled. In
   **Manuscript tools → Read edition**, leave the folder blank to read
   this project and choose **Open reader edition**. Inside an author
   project, use **Editions → Read edition** and enter the published
   folder name instead. Pick a scene and copy a unique quotation from the
   published text. Enter it with your comment and choose **Add anchored
   comment**. Choose **Export reader comments** to create a new JSON
   file. Share just that file with the author. If the edition has changed,
   check the passage again before commenting.
2. Copy the feedback file into the author project. In **Editions →
   Feedback**, enter the book’s stable story ID,
   the original reader package folder and the feedback file. The first
   successful import binds the inbox to that story ID. qt checks all
   comments against the original revision before saving any. A wrong
   revision, unknown original scene, invalid quote or conflicting comment
   ID rejects the batch. Importing an identical comment again preserves its
   status.
3. **Refresh inbox** shows the original quote, line number,
   revision, comment and match against the saved manuscript. A unique match
   in an edited scene shows its current line. A missing or repeated quote
   raises a conflict. Deleted scenes and missing files are flagged separately
   from passage conflicts. Make any desired changes in the editor yourself.
4. Choose **Mark addressed**, **Dismiss** or **Reopen** to change just the
   review status. If the scene or decision changed while you were reading,
   reopen the review to see the latest version. Decisions stay private in
   `.qt/editorial-feedback.json` and never enter reader exports.

The desktop creates one comment per file. Other editors can send multiple
comments for one revision in the same UTF-8 JSON file. Replace the sample
revision with the value in `revision.txt`. Use story-wide comment IDs with
the same character and length limits as scene IDs.

```json
{
  "schema": 1,
  "story_id": "ferry",
  "revision_id": "<64 hex digits>",
  "comments": [
    {
      "id": "alex-001",
      "scene": "pier",
      "quote": "The engine was cold.",
      "comment": "How long has the ferry been here?"
    }
  ]
}
```

### Private author bible

In **Manuscript tools → Interactive publishing → Author bible**, enter
the same stable story ID as the reader edition. Choose a new folder within
the project and select **Publish author bible**. To check an existing export,
enter its folder and story ID, then select **Verify saved bible**. QT checks
the package and reports the schema and record counts. This leaves the working
notebook untouched. Keep the result
private. Its `author-bible.json` includes secrets, planning records, review
states and quotations, even where a reader has yet to discover them.

Schema 1 contains `story_id`, `title`, optional `author`, scene metadata
(including summaries) and the notebook collections `entities`,
`relationships`, `notes`, `threads`, `arcs` and `plans`. It carries no
manuscript files, research directory, chats or saved routes. qt checks
scene references and linked identities when writing and reopening it.

**Export saves any missing IDs in `story/notes.json`.** Record IDs are
unique within their collection. Beat IDs are unique within their arc.
Existing IDs survive edits, reordering and future exports. A notebook with
complete IDs is left untouched. If you already have the notebook open as
text, reload it after migration. All new export commands refuse to replace
an existing output.

## Versions and publishing

Create a named snapshot before a rewrite. **Compare snapshot** shows changed
scenes and line differences. **Restore snapshot** replaces saved novel assets
and creates a recovery snapshot first. In an existing project, history covers
the manifest, its scenes, the style guide, story notes and story structure.
Other files beside the scenes stay untouched. Restoring an earlier order
leaves files added later on disk. In standalone books, history also manages
the entire `manuscript/`, `story/`, `bible/`, `outline/` and `research/` trees.
Keep unrelated material outside these directories. Snapshots live under
`.qt/snapshots/`. If a restore is interrupted, qt offers to recover the pre-restore version
when the project reopens. Keep independent backups of the project.

**Create alternate draft** copies managed files (and, for standalone books, prompt templates) into
`.qt/alternates/`. **Open alternate draft** opens the copy as its own project
with independent scenes, plans and continuity data.

**Publish manuscript** writes a fresh file in `published/`, adding a numeric
suffix if needed. Markdown, DOCX and EPUB are generated locally. For PDF,
install LibreOffice. QT uses a separate temporary profile for each export.
On Windows, QT looks in the standard Program Files installation folders and
then in absolute folders on PATH for `soffice.com`, `soffice.exe` or
`libreoffice.exe`. On macOS it checks the LibreOffice app in Applications.
On Linux and for other macOS installations, put `libreoffice` on PATH.

Compilation keeps manuscript order. A scene marked `Rejected` blocks publication in
all four formats. Review its status before publishing. Use metadata for headings
to avoid duplicating them in scene text. DOCX and EPUB support basic emphasis
and scene breaks. Complex Markdown and page design may require finishing in a
publishing application.


### Review a Harlowe passage privately

Use **Play from beginning**. On Windows, Play and Test
require Google Chrome installed for all users at
`C:\Program Files\Google\Chrome\Application\chrome.exe`. On Linux use Chrome
or Chromium. The experimental macOS player looks for Google Chrome or
Chromium in `/Applications`. Native macOS playback still needs verification.
QT starts a temporary profile for the playtest. You can edit passage
source without a browser.

Open **Review route for Story Memory**
and choose **Pin reviewed route**. Open **Review passage evidence** to compare
a line of visible prose with the passage draft. Check its visit, state and
character range before choosing **Approve passage match**. On a matching
replay, **Forget passage match** removes the association while retaining the
pin. This comparison cannot establish which macro produced a line. It grants
no reader access and adds nothing to chat or manuscript facts.
