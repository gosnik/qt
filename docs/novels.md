# Writing a novel in qt

Choose **New novel** in the workspace header. Enter a title and an absolute
path to a new or empty folder. Existing books open in the editor when you open
their project folder. Both the desktop app and qt-cli recognize a valid
`novel.json` at the project root.

## Drafting

Use **+ Scene** to add a Markdown file. Use **Details** to set the chapter,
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

New books include project prompt templates for brainstorming, scene outlining,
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

1. Select evidence and choose **Record a story fact**. For example, set the
   subject to Elara, the attribute to eye colour and the claim to green.
   Enter comma-separated characters who learn it in this scene.
2. Use **Review and approve story facts** to promote a proposal to canon or
   discard it. **Character profile** groups facts and viewpoint scenes.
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
lookup, not everything a model may already know from chat history.

## Versions and publishing

Create a named snapshot before a rewrite. **Compare snapshot** shows changed
scenes and line differences. **Restore snapshot** replaces saved novel assets
and creates a recovery snapshot first. Managed assets include `novel.json`,
`style.md`, `manuscript/`, `story/`, `bible/`, `outline/` and `research/`.
Keep unrelated material outside these directories. Snapshots live under
`.qt/snapshots/`. If a restore is interrupted, qt offers to recover the pre-restore version
when the project reopens. Keep independent backups of the project.

**Create alternate draft** copies the managed files and prompt templates into
`.qt/alternates/`. **Open alternate draft** opens the copy as its own project
with independent scenes, plans and continuity data.

**Publish manuscript** writes a fresh file in `published/`, adding a numeric
suffix if needed. Markdown, DOCX and EPUB are generated locally. PDF requires
the `libreoffice` executable on PATH and uses a temporary profile. Compilation
includes all scenes in order regardless of status. Use metadata for headings
to avoid duplicating them in scene text. DOCX and EPUB support basic emphasis
and scene breaks. Complex Markdown and page design may require finishing in a
publishing application.
