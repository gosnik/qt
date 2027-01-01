# Writer Style in Novelist

Writer Style turns selected prose into a reusable, author-approved profile for drafting and editing. It follows the **Defining Writer Style** discussion by treating style as a set of tendencies across diction, syntax, cadence, narrative distance, imagery, dialogue, subtext and structure. It distinguishes recurring traits from the tone of a scene, conventions of a genre and the voice of a particular narrator. It records what the writer wants to avoid as well as what they want to preserve.

## Choose material, analyze and approve

Open **Writer Style** under **Manuscript → Writing assistance** or choose **Analyze writer style** from the editor command surface. Keep this action available in an ordinary Markdown project with an empty Manuscript panel. Start with the current selection, selected saved scenes or selected project Markdown files. An explicit editor selection can include unsaved text. Show the source list, exact excerpts and word count before analysis. Let the writer remove passages such as epigraphs or imported copy and optionally label passages by narrator, viewpoint, type of scene or language. Adding a scene and creating `novel.json` remain separate author actions.

**Measure locally** shows sample size, sentence and paragraph length and variation, and punctuation frequency with denominators. Handle Markdown and Unicode explicitly. Show dialogue estimates only for supported conventions and label them as estimates. Omit measurements when the language, markup or sample coverage makes them unreliable. Show per-source results alongside the aggregate so the writer can see the effect of a long scene or a dialogue-heavy passage.

**Interpret with a model** is optional. Show the selected provider and model and preview the exact bounded excerpts and instructions before Send. Use a dedicated completion with the previewed payload. Run it outside the chat and use the same provider/model at dispatch. The reply proposes a structured draft with passage evidence. A local-only session can still save a profile from author-entered notes and measurements.

Review findings with links to the source passage, its context and any conflicting examples. The writer can accept, edit or discard each finding and add their own **Preserve** and **Avoid** guidance. Example guidance might be “Keep interior reactions brief in action” and “Avoid dialogue tags that explain an emotion already present in the exchange.” A short sample can support a passage-specific observation. Show the coverage for any proposed broader tendency. Keep a new analysis separate from the approved profile until the writer explicitly saves it.

## What the profile records

| Section | What belongs there |
|---|---|
| Language and cadence | Diction, syntax, sentence and paragraph patterns, punctuation and emphasis |
| Narrative voice | Distance, point of view, where attention goes, and how the narrator frames people or events |
| Scene movement | Pacing, information withheld or revealed, dialogue and subtext, emotional expression and humour |
| Description | Sensory focus, imagery, figurative language and the density of detail |
| Context and author guidance | What recurs, what varies by narrator or scene, and explicit preferences and avoidances |

Start with one named, versioned profile per project. Store the approved notes, context, analysis coverage, analyzer version, optional provider/model provenance and source references. Bind references to a project artifact or scene ID where available, a document revision and a range. Verify model citations against the submitted text and map them back to that revision. Keep excerpts in the analysis session. A changed or missing source shows stale evidence with an option to reanalyze. The last approved guidance remains available, with its status visible. Present each trait with evidence and interpretive limits.

## Share approved guidance with other Novelist components

Give components one host-owned reader for a bounded, versioned guidance object scoped to the active project. It supplies the profile name and revision, approved **Preserve** and **Avoid** notes, and relevant contextual guidance where the user selected a matching context. Source excerpts, private citations, unapproved suggestions and raw measurements stay in Writer Style. Components can show the applied revision and offer **Use Writer Style** at the point where the author requests assistance.

Use it first in **selection review**. Add the reviewed guidance to the existing editable, unsent draft and show the author exactly what will be included. Reuse that same object for draft/line-edit assistance, then make it an explicit option in route reviews whose task benefits from voice or cadence. Show the resulting payload in the route preview. Continuity and fact checks continue to use story evidence. Existing `style.md` remains the author's editable guide and retains its existing read path. Explicit instructions for a task and author-written preferences take precedence over inferred tendencies. If an operation has no approved profile, its existing workflow remains available. [Writing workshop](novels.md) · [Route review](../crates/qt-app/src/manuscript/preview.rs) · [Manuscript tool](../crates/qt-runtime/src/novel.rs)

## Package and persistence

Register Writer Style as a host-rendered Novelist action through the existing `manuscript.ui` contract and package review flow. Keep prose access, local measurement, profile validation, model dispatch and persistence in the host and `qt-novel`. Use an atomic, revision-checked project-local file under `.qt/novelist/` through existing file guards. Keep this author data out of manuscript output and reader packages. The author can clear the saved profile. Disabling or revoking Novelist stops its actions and profile use while preserving authored data and ordinary editing. The current manuscript registration contract keeps script execution separate from document data. [Workbench SDK](workbench-sdk.md#host-rendered-manuscript-contributions)

Reuse the selected-excerpt flow and isolated completion pattern. Recheck the current package grant, source revisions and selected provider/model immediately before dispatch. Require a fresh preview when the sources or model change. Release the package lease during the provider request and reacquire it to validate authorization and source revisions on completion. Reject out-of-sample citations and malformed results. Persist approval separately from analysis using the expected profile revision to protect later author edits. [Editor selection](../crates/qt-app/src/files/focus.rs) · [Isolated completion](../crates/qt-core/src/engine.rs)

## Acceptance checks

1. In an existing folder, analyze a selected passage using local measurement, then analyze two saved scenes with different narrators. Check that selection boundaries and grouping are respected, Markdown markup stays out of measurements, and short or unsupported samples show their limits. Save author guidance without creating or modifying `novel.json` or `style.md`.
2. With a fixture provider, preview and send only the exact selected sample payload. Verify that no request is sent during preview or local analysis. Exercise one valid citation, one invented citation, a source edit between Preview and Send, and a revocation or source edit during analysis. Confirm that the approved revision survives each failed attempt.
3. Save a profile, restart, and use its approved guidance in selection review. Check that the editable composer preserves an existing draft, the author can inspect the added guidance, and no source corpus or other project is silently included. Compare the result with the same review without Writer Style.
4. Change a sample and verify stale-source labeling. Disable and re-enable the package to check ordinary editor availability and approved-profile recovery. Verify that reader and manuscript exports exclude the profile. Keep additional consumers open until each previews and uses the intended guidance revision.

## Versions and recovery

**Save version** and **Alternate** include the approved Writer Style profile with the manuscript, separately from `style.md`. QT saves its guidance and existing source references. A version does not archive an analysis session, copy unrelated project files or automatically approve a moved or changed sample. An alternate resolves references in its own project.

The [restore review](workspace-examples/style-restore-review.png) names the current and saved revisions. Changing either profile after review requires a fresh confirmation, even if the revision number is unchanged. A version without a profile clears the active approval. The automatic recovery copy preserves what was active before restore. Unsaved guidance remains separate from approval in the current window.

On an isolated copy of Legacy Coast, `sdk/check-style-history.py` captured revision 1, changed only the approved guidance to revision 2 and restored the first version. The [reopened window](workspace-examples/style-restore-reopened.png) showed the original Preserve and Avoid notes. The recovery copy held revision 2. The alternate retained revision 1. The fixture recorded no provider calls and verified the bytes of the other project files.
