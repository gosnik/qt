# Writing a novel in qt

Choose **Write** in any local project. Open an existing Markdown or plain
text file from Explorer or with Ctrl/Cmd+P. **New draft** creates an empty
`Draft.md` in the project folder, using a numbered name if needed. Switching
modes leaves open edits intact and creates no manuscript files.

## Organize existing files

1. In **Write**, click **+** beside a `.md` or `.markdown` file in Explorer.
   Enter a chapter name and confirm the scene title. Leave the chapter blank
   to put the scene under **Unassigned**.
2. Drag more Markdown files from **Project files** onto a chapter. Use **+**
   and enter a new chapter name to start another chapter.
3. Drag scenes onto one another to reorder them, or onto a chapter heading
   to move them there. Drag a chapter heading onto another to reorder the
   chapters together with their scenes. Click a heading to collapse it.
4. Use the pencil beside a chapter or scene to rename it. If you move a
   linked file outside qt, update **Source file** to its new relative path.

The Markdown files stay where they are. Each file represents one scene.
The first scene creates `novel.json` at the project root. It records scene
IDs, paths, chapter names and publication order. qt also creates missing
`style.md` and `story/notes.json` files. Existing files at these paths
serve as the project's style guide and story notebook. Use **Manuscript**
to see word targets and author resources, then **Files** to return to Explorer.

**Novel menu** provides the full workshop in this same folder. To start
without linking a file, choose **Novel menu → Enable novel tools in this
project**. A separate book folder remains optional. Both qt and qt-cli
recognize `novel.json` when you reopen the project.

Before you add a manuscript, the writing assistant uses the conversation
and attached passages. Afterward it can also read the manuscript. Choose
**Develop** to return to coding tools in a mixed project. The mode applies
to all threads in the open project. Wait for running threads before switching.

## Arrange the workspace

**Editor** shows Explorer and Editor. **Split** adds Assistant on the right.
Drag a panel tab to the center of another pane to group them, or to an edge
to dock it beside, above or below the other pane. Drag dividers to resize.
Each view keeps its own layout while the project is open. The **Reset layout**
button in the upper right restores the current view's default.

## Drafting

Use **Scene** to add a Markdown file. Use **Details** to set the chapter,
POV, story day, location, drafting status and scene summary. Chapter names group
adjacent scenes. Drag a scene onto another scene in the navigator or **Novel
menu → Corkboard** to move it to that position. The order in the manifest
controls publication and scene cutoffs. IDs and paths remain stable.

The editor wraps prose. **Focus** hides the project and manuscript sidebars.
**Widen** changes the reading width. **Novel menu** also offers typewriter
scrolling with extra space around the cursor. Save with Ctrl/Cmd+S. The
navigator includes unsaved text in word counts. Reports, snapshots, changes
to project data and publication operate on saved files. Save edits first.

**Book settings and targets** controls title, author, total and daily targets,
front matter (use literal `\n` for line breaks) and headings (`true` or
`false`). The defaults are 90,000 words and 500 words per day. Daily progress
measures net change from the first saved count qt observes on that local date.
Counts use whitespace-separated words containing letters or numbers.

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
5. **Search manuscript** reports matching saved passages and notes. The
   in-memory scene index is rebuilt as text changes. **Timeline** orders scenes
   by day. **Pacing** shows relative scene lengths, including drafts.

**Story notes** opens `story/notes.json`, which includes examples of each
record shape in `_schema`. Use it for detailed edits, such as adding a later
`known_by` entry to an earlier fact. Scene summaries, approved facts and plans
remain author-controlled. Assistant replies and compacted conversations do
not automatically become story data. A scene cutoff limits a particular
lookup. Ordinary chat can still include earlier messages and other project data.

## Import from Twine

Choose **Write → Novel menu → Import from Twine**. Enter the absolute
path to one published Twine 2 HTML story or a single UTF-8 Twee 3 source file
(`.tw` or `.twee`). Give the new project its own empty folder or a new folder
under an existing directory. qt takes the title from the story. The original
file and the current project stay unchanged.

Each passage becomes a Markdown scene. qt maps the declared start passage to
the graph entry, and converts static links such as `[[Dock]]`, `[[Go->Dock]]`,
`[[Dock<-Go]]` and `[[Go|Dock]]` to choices. Standalone links become buttons
in preview. Inline links keep their labels in the prose. Check the entry
before reading, especially when the original has no start passage.

Read `research/import-report.md` for warnings. The importer skips passages
tagged `script`, `stylesheet`, `Twine.private` or `Twine.system` in both
HTML and Twee files. This is a prose and static link import. Story formats, scripts, styles, media and macro behaviour do not run.
Macro text may remain in the manuscript and conditional links can appear as
unconditional choices. Review those passages before publishing. Import each
story separately from a multi-story archive.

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

### Route continuity

Record a claim in its source scene. Use `fact` for an established truth,
`belief` for what someone believes, or `secret` for a hidden truth. Approval
of a belief establishes that it is held. The continuity checker excludes
beliefs when looking for contradictory facts. A character can believe the
ferry has sunk while the reader knows it is still afloat.

**Known by** records characters who learn the claim in the source scene.
Leave it blank for a secret nobody has learned yet. To record a later
discovery, open the scene where it happens and choose **Reveal a story
record**. Pick the record, then enter `reader`, character names or `@ID`s,
separated by commas. The notebook stores character events in `known_by` and
reader events in `reader_at`, an array of scene IDs. Each event applies only
on paths through that scene. Older records without reader events stay hidden
from the reader until explicitly revealed. Give a hand-written note a unique
`id` before using the reveal picker.

In **Reader preview → Continuity**, choose a viewpoint.

- **Reader discoveries** and **Character knowledge** require approved evidence
  and a discovery for that viewpoint on the current path. Sourced linked
  profiles must also be visible. **Back** removes events when their last
  visit leaves the route. **Show prose** returns to the same scene.
- The author view includes approved claims with evidence on this path, even
  when undiscovered. **Compare** includes spoilers from other branches.
  Always, Sometimes and Never describe discovery across every route from
  the entry to the current scene, including repeated visits through loops.
  The report shows evidence for the selected route separately.
- **Ask assistant** is available only on a reader or character report.
  Continuing sends the question and the displayed report to the selected
  model in a fresh request without tools, chat history, scene prose, project
  instructions or author comparisons. qt rechecks the route and report
  before sending. Each question stands alone. The answer stays in preview
  and disappears when you leave the report.
- **Review continuity** sends the displayed reader or character evidence and
  the ordered scene IDs visited on this route to the selected model. qt
  checks each quoted claim against the displayed report and confirms the
  cited scene is listed as evidence for it. Each review runs in isolation
  with no tools or prior answers.
  Check the citations before acting on the advice. Leaving the report
  discards the review. The model cannot apply changes from this view.

### Author reviews of a reading route

Save the draft and open **Novel menu → Reader preview**. Follow the choices
you want to examine, or resume a saved route. From the prose view, choose
**Review route** and select a focus.

| Review | What to check |
| --- | --- |
| Branch | Whether each chosen decision has a clear consequence, including at joins and loops |
| Dialogue | Voice, attribution, subtext and what speakers could know |
| Mystery | Clue order, red herrings, fair deductions and the timing of reveals |
| Pacing | Tension, transitions, repeated beats and opportunities to cut or expand |
| Adaptation | How a screenplay could convey internal exposition and decisions through action, dialogue or sound |
| Continuity | Time, location, objects, knowledge and the consequences of earlier events |

**Review route** is an author action. Inspect the task, visits, choices and
prose before choosing **Send to selected model**. A visit includes the
scene ID, the selected incoming choice when present and whether it is an
ending. Repeated scenes keep their visit numbers and share the same text.
The request includes the full saved Markdown of visited scenes, which may
contain spoilers. It excludes other branches, notebook records, tools, chat
history and earlier replies. To check only what someone knows, use
**Continuity → Reader discoveries** or **Character knowledge** instead.

A request larger than 128 KiB is refused. Go back to a shorter route to
reduce the amount sent. qt asks for the strongest observation and rechecks
the saved route when the reply arrives. If the evidence changed, start a
fresh preview. For each of up to eight returned findings, qt checks that
the cited scene matches the visit and that the quote occurs in the scene.
A malformed reply or invalid citation rejects the whole reply. Check the
advice yourself, since a matching quote cannot verify the interpretation.
If a suggested replacement repeats the quote exactly, only the advice is shown.

- **Dismiss** drops a finding without saving anything. **Return to route**
  discards the review, including any pending reply.
- When the model suggests replacement prose, compare it with the cited
  passage. **Approve and save replacement** writes the change to that scene.
  A suggested deletion has a separate explicit deletion label.
- **Propose fact** or **Propose relationship** lets you enter a record in
  your own words with the cited passage as evidence. Use existing profile
  IDs for relationship endpoints. Review the proposal separately in
  **Review and approve story records** or **Review relationships**. It remains
  proposed until you approve it.

qt checks the route, saved text, unique passage and notebook revision before
writing. A successful write closes the review. If the draft changes, open
a fresh preview to review the latest evidence.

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

Use **Novel menu → Export reader package (JSON and Markdown)**. Enter a
stable story ID and a new folder under an existing directory. Relative paths
start at the project root. Keep the ID across editions and choose a new
folder for each export. qt reloads the result to verify it.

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
Exports use the earliest schema that supports the story. Readers should
reject unsupported versions to avoid offering invalid choices.

### Compare reader editions

Each reader export includes `revision.txt`, a lowercase SHA-256 ID derived
from the public manifest values and all scene Markdown in order. An unchanged
re-export has the same ID. Changes to private notes or reading history have
no effect. qt recalculates the ID when checking feedback or comparing
editions, including older packages without this file. Preserve the original
package for each review round.

Choose **Novel menu → Compare reader packages** and enter the older and
newer package directories in that order. Both packages must use the same
story ID. Keep scene IDs stable across exports so qt can recognize a rename
and separately report changes to prose, ordering, choices, rules and endings.
Choices are matched by label within each scene. Changing a label appears as
a removal and an addition. The report leaves both editions untouched.

### Editorial feedback

1. In **Novel menu → Export editorial feedback**, select a reader package
   folder and enter a unique comment ID such as `alex-001`, the scene ID,
   an exact quotation from the published Markdown and your comment. Use a
   longer quotation if the passage repeats. Save to a new JSON file outside
   the package. Share just that file with the author.
2. In **Import editorial feedback**, enter the book’s stable story ID,
   the original reader package folder and the feedback file. The first
   successful import binds the inbox to that story ID. qt checks all
   comments against the original revision before saving any. A wrong
   revision, unknown original scene, invalid quote or conflicting comment
   ID rejects the batch. Importing an identical comment again preserves its
   status.
3. **Review editorial feedback** shows the original quote, line number,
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

Choose **Novel menu → Export private author bible** and use the same story
ID as the reader edition. Choose a separate new directory. Keep the result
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
suffix if needed. Markdown, DOCX and EPUB are generated locally. PDF requires
the `libreoffice` executable on PATH and uses a temporary profile. Compilation
keeps manuscript order. A scene marked `Rejected` blocks publication in
all four formats. Review its status before publishing. Use metadata for headings
to avoid duplicating them in scene text. DOCX and EPUB support basic emphasis
and scene breaks. Complex Markdown and page design may require finishing in a
publishing application.
