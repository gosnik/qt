# YouTube authoring in QT

Extend the Publisher workbench with **Script & shots** and **Final-cut review**. Start with one episode. Carry its brief, script and shot evidence into the review of the actual finished video, then hand the approved findings and timing changes to the existing release workflow. The authoring gates run locally and are independent of channel connection and upload. [Publisher release plan](youtube-publisher-plan.md)

## YA1 · Script to cut

Open an episode in Publisher, enter the audience promise and import or write its script. Use a compact beat list beside the script and a shot inspector for the selected beat. Each beat has an objective, intended duration or order, source links and a stable ID. Each shot records its role, such as on-camera, screen capture, B-roll or voice-over, and its status, such as To capture, Captured or Pickup. A captured shot can reference an approved project asset and time range. Keep a single editable script source, with the shot list anchored to its saved revision.

- Let the author reorder beats and update shot status while preserving identity and source references. Show missing mandatory shots, unsourced claims and unresolved pickups. Open a source file or selected media range from its row. Keep planned durations visible as estimates until matched to the cut.
- Offer an optional **Suggest beats and shots** action. Preview the exact brief and source passages before the model runs. Keep suggestions editable and require the author to accept each change to the script or shot list. Highlight source references the author needs to check. A manual workflow remains available.
- Save the script revision, shot plan and source references with the Publisher episode. Keep a stable planning identity while the author explicitly replaces the cut for that episode. Check the current workbench grant and expected revision on write. Load existing release records with an empty authoring plan and retain their review history. [Publisher release binding](../crates/qt-extensions/src/workbench/publisher/release.rs) · [Workbench SDK](workbench-sdk.md)

### Previous scripts

After saving a changed plan, choose **Previous scripts** beside **Save reviewed script**. Browse [an earlier script](workspace-examples/publisher-script-history.png) and its shot list. **Earlier script** follows the next link. **Back to script** returns to the current version. These views are read-only. They show saved footage ranges and source hashes without reopening the old files.

A changed script or source revision preserves the preceding nonempty plan in a private, content-addressed file for this episode. A save that only confirms an unchanged plan adds no snapshot. Keep the history directory with the episode at its original storage location. Snapshot integrity includes that location. Earlier installations cannot recover full revisions that were never stored. The reader checks up to 4,096 links and 900,000 bytes per snapshot. Missing or damaged snapshots produce an error.

On Linux the isolated suggestion gate browsed v2 with an extra overlay and v1 with the original shot only. Returning to v3 left the episode byte-identical. The fixture reopened history through another manager, including reimport, a changed source digest and captured footage. It removed the source files before browsing and rejected damaged, stale, cross-episode and revoked reads.

### Claims to check

In a script beat, open **Claims to check** and choose **Mark claim**. Narrow the prefilled line to the statement you want to verify. A blank quote tracks an unsourced statement in **To check**. Otherwise, save a unique exact quotation from the project source. QT checks up to 16 author-marked claims per beat and flags wording that no longer appears in the line. It does not infer which statements need evidence.

In **Final-cut review**, choose [Review marked claim](workspace-examples/publisher-marked-claim.png) to start with that statement and quotation. The finding, optional model request and review approval are separate choices. Planned claims and quotations are private. They stay out of the production sheet.

### Suggest beats and shots

Choose a saved beat and select **Suggest beats and shots** beside **Open source**. Optionally paste a unique, exact source excerpt of up to 4,096 bytes. **Preview request** shows the destination model and the complete instructions and input. The model sees only the audience promise, selected title, script line and chosen excerpt. **Send request** uses a single isolated completion without conversation history or tools. The combined input is limited to 16 KiB.

Edit either [proposed field](workspace-examples/publisher-suggestion.png). Select **Replace script line** or **Add planned shot** independently. **Apply selected** updates the draft. Check it before **Save reviewed script**. An added shot starts as optional and planned. Changes to the saved episode, workbench grant or source invalidate the request. A different model requires another preview.

The isolated Linux gate `sdk/check-publisher-suggest.py QT OUTPUT CLI CUT_FIXTURE` captured the provider request on loopback. Preview sent nothing. The edited shot was saved alone in v2, and the edited line alone in v3. The remaining fields, source bytes and release files stayed unchanged. Changing the source before dispatch blocked the request. Changing it while the provider waited invalidated the reply.

### Import an episode script

Open **Script & shots → Import Markdown script**, enter a saved project path and choose **Preview script**. The first line gives the audience promise. Each second-level heading names a beat. For example, save this in `script.md`.

```markdown
# Three design tips

## Grid
Start with a shared left edge.

## Type
Give the title room to lead.

## Colour
Repeat a single accent.
```

Review the [proposed beats](workspace-examples/publisher-markdown-import.png), including the source revision, time estimates and shot counts. **Cancel import** leaves the plan unchanged. **Save imported script** creates a new plan revision and expires the current cut review. Reimport matches the same unique beat titles in the same file. Publisher edits the episode plan. It never writes back to the Markdown input. Reimport previews the incoming order alongside the saved wording. In the [reimport comparison](workspace-examples/publisher-reconcile.png), select **Use incoming promise** or **Use incoming line** for each replacement you want. All other wording stays as saved. Moving a section preserves its shot records and cue assignments. Adding, removing or renaming sections requires manual reconciliation. Save any pending script edits before importing.

Use a visible, local UTF-8 `.md` or `.markdown` file up to 256 KiB with one to 100 beats. The importer recognizes this simple heading structure only. It refuses duplicate headings, empty beats, fenced code, Setext headings and ambiguous preambles. A newly created beat starts with one planned shot, a ten-second estimate and an initial cue assignment in file order. Verify those estimates and cue matches against the cut. The file hash establishes which script was read. It does not substantiate claims in the script.

Linux build `1c3e0574` ran `sdk/check-publisher-source.py --import-script --cut-fixture target/p5-rc/owner146-cut-fixture` with the Field Notes cut. Cancellation and a source changed after preview both left the plan absent. Fresh confirmation created v1. Reopening and moving Type before Grid produced v2 with the original IDs, shot records and a new file hash. The original video and transcript were unchanged. No provider call or release review occurred.

### Attach footage to a shot

Choose **Link footage** in **Script & shots**. Enter a project video and the start and end times in milliseconds. The range includes the start and excludes the end. If the beat already has a matched cut, its range and video are offered as a starting point. **Preview range** shows the first frame and lets you inspect the video revision. **Use this range** changes the draft. **Save reviewed script** commits the link. Marking the shot Captured or requesting a pickup is a separate choice.

**View footage** opens the saved range. Remove a stale link before accepting a replacement at the same path. Removing the link leaves the shot and its capture status intact. Up to 1,000 links across 16 distinct project videos are checked by digest and duration when saving and validating the cut. A linked shot in a production sheet includes its optional `footage` record with path, SHA-256 hash, start and end milliseconds. Planned time, source footage and final-cut cues remain separate.

The Linux Field Notes gate `sdk/check-publisher-source.py --footage --cut-fixture target/p5-rc/owner146-cut-fixture` [previewed Grid](workspace-examples/publisher-shot-range.png) from 0 to 12,000 ms. Reopening the same profile recovered the exact range. Appending a valid MP4 free box changed the hash and blocked reuse. Removal preserved the Captured status and the shot and beat IDs. The release record and transcript did not change.

## YA2 · Review the finished cut

Select the approved script revision and prepare the finished video and timed transcript through Publisher. Use a two-column **Planned** and **In the cut** comparison, with the video frame and exact cue available beside each finding. Match script beats to final time ranges. Offer exact and text-based matches first, let the author correct them, and preserve their order on the actual timeline. The author can mark a change intentional, request a pickup or flag evidence for another check.

- Show coverage of the audience promise, missing or moved beats, changed wording or claims, and chapters or captions that need an updated time. Tie each finding to a planned beat and an actual cue or range when available. Label findings from transcript evidence and visual checks separately. A promised demonstration needs a visual check by the author. A changed claim needs its approved source and quoted cue for comparison.
- Reuse Publisher's guarded timecode, transcript and frame preview. Pin findings and final-cut approval to the episode ID, script revision, video hash, transcript revision and reviewed timing. Revalidate on prepare, approval and any approved handoff to release metadata. A changed file at the same path or with the same duration still expires the earlier review. Allow an author to open the history of an earlier approved cut.
- Support optional scoped AI review against the exact previewed brief, script, cues and selected source evidence. Return cited suggestions for review. Keep transcript and media changes, caption edits and release approval as separate author actions. Record the author-approved final-cut review for release handoff without granting upload authority. [Timed transcript checks](../crates/qt-extensions/src/workbench/publisher.rs) · [Guarded frame preview](../crates/qt-extensions/src/workbench/publisher/media.rs)

The narrow dock stacks differing lines. Widen it to at least 510 points of content width to [compare both columns](workspace-examples/publisher-wide-review.png). Click the time range to inspect the cue-start frame with that beat. The frame is a still. It cannot confirm what happens throughout the interval.

### Check coverage

Select **Check coverage** next to the promise in **Final-cut review**. The [local report](workspace-examples/publisher-coverage.png) shows which words from the brief occur in the script and captions. It compares up to 64 distinct case-folded alphanumeric words of up to 128 bytes each. Word matches display the first 12 beat and cue numbers. Missing words may indicate a paraphrase or a visual demonstration. Watch the relevant footage and record your own visual finding.

Compare the planned and actual time ranges for each beat. The report indicates moves, conflicting or missing assignments, unassigned cues and chapter discrepancies in the editable release. Suggested matches and assigned captions remain separate. **Edit beat** returns to that beat in the script. **Back to review** leaves the plan unchanged. Run the check again for a fresh snapshot after an external change. No model request is involved.

The Linux desktop gate `sdk/check-publisher-claim.py --coverage` opened Colour from the report with the same episode and transcript bytes. The fixture tests covered revised chapter starts, extra chapters, conflicts, missing cues and a changed source.

### Check a claim

In **Final-cut review**, choose **Check claim** for the relevant beat. Select the wording to check, paste a unique quotation from the saved source and write your finding. [Preview the comparison](workspace-examples/publisher-claim-preview.png) before choosing **Use in review**. The character positions refer to Unicode scalar values in the saved text. Quotes match case and punctuation exactly. You can remove the evidence before approving the cut.

Approval records the quotation, source revision, transcript text and time range in the private review. The production sheet omits the finding and its quoted evidence. Changing a source requires a fresh review. The Linux desktop run in `sdk/check-publisher-claim.py` approved a two-accent claim against the single accent in Colour at 00:24–00:36 and recovered the same review after restart. This compares written evidence. The author still checks the actual footage.

### Ask for a second reading

At the claim preview, choose **Preview claim request**. This sends nothing until you choose **Send for review**. The input includes the brief, title, line, claim, exact quotation, caption text and start and end times. The separate author finding, source path, video and release fields stay local. The reply must repeat the source quotation and caption text exactly. That check establishes which passages the response cites. You still decide whether its reasoning is sound.

Edit the [proposed finding](workspace-examples/publisher-claim-advice.png) before **Use as draft finding**. This replaces the temporary finding. Preview the evidence again, then decide whether to include it in your review. QT verifies the same model, package grant, saved episode, source, cut and transcript around the request and before applying the result. The local Linux gate in `sdk/check-publisher-claim.py --advice` rejected a wrong quotation and accepted a correctly cited draft. The corrected finding survived separate approval and restart.

## YA2a · Verify both on one finished episode

Use the original 36-second **Field Notes / Design** finished episode from the existing Publisher fixture. Its three timed cards are **Grid** at 00:00–00:12, **Type** at 00:12–00:24, and **Colour** at 00:24–00:36. Keep that same video hash and timed transcript through both workflows. The fixture supplies timed on-screen text and real frames for the evidence checks. [Offline episode builder](../sdk/fixtures/publisher/build.sh) · [Timed text](../sdk/fixtures/publisher/title-cards.srt)

1. **Script to cut.** Within one Publisher episode, write a brief promising three design tips and a before/after slide. Plan Type before Grid, and script “Repeat two accents” for Colour. Give each beat an ID and at least one shot. Attach a local brief/source reference, link one captured shot, mark a pickup, then reorder a shot without changing its beat. Reopen QT and check the plan, IDs, links and statuses.
2. **Final-cut comparison.** Select the fixture video and its matching transcript in that episode. Match the three beats to the captured ranges. Review the order change, and verify the Colour finding quotes “Repeat a single accent” from 00:24–00:36 against the approved script. The before/after promise requires a visual check. Open its assigned range and record the author's finding. Trace an outdated chapter marker to the new Type start at 00:12 and approve the proposed timing update separately.
3. **Approval and stale input.** Mark the order change intentional, retain the pickup decision and approve the cut review. Reopen the episode and verify the same script revision, media hashes, time-linked findings and handoff state in Publisher. Change the script, video bytes or transcript in separate checks. Confirm stale decisions become visible and require a fresh review before handoff. Run the desktop path on an isolated display and record evidence for both workspaces. Keep this gate open until both new workflows pass on the same episode.

**Baseline.** The existing fixture rebuilt offline as H.264 at 24 fps and 36.000 seconds with three contiguous cues. The focused `release_review_is_bound_to_project_cut_and_metadata` test passed against that video. This establishes the release-review foundation and fixture readiness. YA2a tracks the new authoring and comparison checks. [Existing integration test](../crates/qt-extensions/src/workbench/publisher/tests.rs)

## YA3 · Editor handoff and production follow-through

Export portable shot lists, pickup notes and actual cut markers with stable beat IDs, source references and explicit time units. Keep planned timestamps and final-cut time ranges in distinct fields. Add one editor adapter when the target workflow is selected and verify a round trip against the same cut. Add timestamped collaborator notes and carry accepted changes back into a new review revision.

### Portable production sheet

In **Final-cut review**, choose **Export production sheet** after approving the current cut. QT writes a new `production-v<review>-<digest>.json` in the project root. The filename is deterministic for the sheet contents. Export refuses to overwrite an existing file. The separate **Copy approved chapters to metadata** action still controls changes to the release draft.

The `qt.production-sheet.v1` format uses project-relative paths and milliseconds from zero. It carries the episode ID, review version, script revision, video digest, parsed transcript revision and a map of referenced file paths to SHA-256 digests. Preserve IDs as opaque strings.

- `shots` follows script order. All shots on one beat share that beat’s estimated `planned_start_ms` and `planned_end_ms`. These are cumulative estimates, including time for a beat just once.
- `pickups` repeats only rows marked Pickup, including the shot role. Match them by `shot_id`.
- `markers` follows the finished cut. Each row uses the beat’s actual `start_ms`, exclusive `end_ms` and zero-based starting `cue_index`. A multi-cue row adds an inclusive `last_cue_index`. Join to the shot list by `beat_id`. A cue end can precede the next marker.

[Field Notes export](workspace-examples/publisher-sheet.png) shows the local action and result. Type starts at 0 ms in the plan and 12000 ms in the cut. Both Grid shots share one planned range and only the comparison slide needs a pickup. The sheet includes source paths, titles and shot roles. Check them before sharing. Video, transcript contents, private review decisions, release metadata and credentials are omitted. The first editor adapter uses Blender Video Sequencer.

### Timestamped reviewer feedback

In **Final-cut review → Reviewer feedback**, select a beat, set the absolute time in milliseconds and enter the reviewer’s name and note. QT starts at the first millisecond of the matched range. Notes can fall anywhere before its exclusive end, including pauses between the selected captions. **Save private note** stores the attributed comment against this review in the local Publisher record. Attribution is entered manually. No account or network connection is involved.

Select the notes to accept, update a wording or visual finding, then choose **Accept and approve new review**. The next revision preserves chapter timing, script, cut evidence and earlier decisions in history. It references the selected note numbers on the preceding review. All comments stay on that source revision, including comments you left unselected. Look under **Revisions and previous reviews** to read them. Changing a finding does not edit the script or video, schedule a pickup, or change release metadata.

The isolated Field Notes run restored [Jo’s Colour note at 00:24.000](workspace-examples/publisher-feedback.png) after restart. [Revision 3](workspace-examples/publisher-revision.png) accepted note #1 from v2 and recorded the missing comparison as a pickup before release. Comparing the exported JSON showed only the review version changed. The release record was byte-identical. The fixture also checks for conflicts when a script save races a new note, a revoked grant, an invalid time or note index, and unchanged findings.

### Blender Video Sequencer round trip

The [local adapter](../sdk/publisher-blender.py) creates a review timeline from a production sheet and its original project video. Use a trusted local cut at a constant whole-number rate of 1–240 fps. The tested editor is Blender 5.3.1. This workflow exchanges timing and comments for one unchanged video strip. Audio mixing, retiming, fractional frame rates and importing edited cuts are outside this adapter.

1. In **Final-cut review**, export the production sheet. From the project directory, point `adapter` to the installed script and `sheet` to the exact exported file. Use a new name for the Blender project.

```sh
adapter=/path/to/qt/sdk/publisher-blender.py
sheet=production-v3-c303e9ee3df4300b.json
blender --background --factory-startup --disable-autoexec --python-exit-code 1 \
  --python "$adapter" -- "$sheet" review.blend
```

2. Open `review.blend` in Blender. Leave the QT markers in place. At a frame inside a matched beat, add a timeline marker and rename it to something like `Note: Hold the type card longer`. Keep the entire name under 63 UTF-8 bytes to avoid Blender truncation. Save the project.
3. Return 1–100 notes to a **new** JSON file. The author is manually supplied. This local file contains the comments and reviewer name. Keep it private and check project sharing settings.

```sh
blender --background --factory-startup --disable-autoexec --python-exit-code 1 \
  --python "$adapter" -- "$sheet" review.blend --feedback feedback.json --author Lee
```

4. In **Reviewer feedback → From Blender Video Sequencer**, preview the returned JSON. Publisher checks the current review, sheet digest, beat IDs, frames and note ranges. Choose **Use as draft**, verify the editable fields, then **Save private note**. The preview is a snapshot. Reopen it for changes to the return file. QT reads JSON only. It does not execute Blender or load the editor project.

**Field Notes verification.** Blender reopened the 36-second, 24 fps strip with Grid, Type and Colour markers at frames 1, 289 and 577. A scripted edit in Blender added a note at frame 313. After another save and reopen, [the isolated desktop](workspace-examples/publisher-blender.png) mapped it to Type at 13000 ms. Preview and draft left the authoring record unchanged. Saving wrote the note to review v3 without changing the release record. The [repeatable Blender check](../sdk/check-publisher-blender.sh) takes a Field Notes production sheet path and also confirms a one-frame shift of the Type marker prevents return. Set `BLENDER` to the executable path if necessary. The Rust fixture checks stale sheets, marker drift, unsafe paths and out-of-range notes.

## YA4 · Series memory, repurposing and accessibility

Track outstanding promises, already-covered topics, reusable source clips and approved production preferences across a series. Link any suggestion to a finished episode and its cut revision. Draft potential short clips, alternate openings, caption corrections and localization tasks as separate reviewable outputs. When available, use authorized analytics and creator-selected audience feedback as evidence for the next episode. Preserve a separate release approval for every derivative. [Publisher analytics and release plan](youtube-publisher-plan.md)

### Project series library

**Publisher → Series** keeps a private planning library for the current project. Each named episode has its own script and release record. Keep earlier video and transcript files at their original paths when preparing another cut.

1. With a saved and reviewed cut, choose a beat and a category. Record a promise to revisit, a covered topic, reusable footage, a production preference, or a draft for a short, alternate opening, caption correction or localization task.
2. **Save series draft** captures the exact beat, cue range, original media paths, episode, review version and video, transcript and script revisions. Check **Source revisions** before choosing **Approve for reuse**. Close outdated entries or fulfilled promises to keep them in history.
3. In a later episode, choose **Append to script brief**. QT checks the original review, local video and transcript again and adds the approved text and source range to the editable audience promise. Existing text stays in place. Saving the script is a separate action. **Refresh library** reads changes from another window.

The [isolated desktop run](workspace-examples/publisher-series.png) approved a Type callback from Field Notes review v3, restarted and prepared a different grayscale cut. The [unsaved brief](workspace-examples/publisher-reuse.png) included the original 12000–24000 ms range. Neither the stored script nor the release record changed. Disabling the package, changing the source media, closing an entry or using an outdated library version blocks reuse.

Library entries stay within the source project.

### Creator-selected feedback

In **Series**, select a beat from a reviewed cut, then choose **Audience feedback**. Enter a source label, paste the selected comment and write a separate lesson. The source and quote are private project records supplied by the creator. QT does not fetch a comment or verify the speaker.

**Save series draft** retains the original words alongside the cut, script and transcript revisions. Review them before **Approve for reuse**. **Append to script brief** copies the lesson and its original video, time range and review number. The label and comment stay out of the brief. Treat the lesson as reusable text and omit identifying details from it. Closing the entry prevents future reuse. Existing briefs remain editable.

An isolated Linux desktop run on binary `961c4d820e11` [approved the Colour lesson](workspace-examples/publisher-feedback-approved.png) at 24–36 seconds of Field Notes review v2. After restart the creator added a second episode and [appended the lesson](workspace-examples/publisher-feedback-brief.png) to its unsaved brief. The brief contained “show the comparison sooner” and the video, exact millisecond range and review number. It omitted the test source label and private quote. The saved original script and series bytes matched. The check observed no release edits or provider calls. The domain test independently exercised an unapproved draft, a stale library, a changed source, closure and revocation.

The [read-only analytics connection](youtube-publisher-plan.md#y5--learn-from-published-episodes) still needs separate authorization and verification.

### Short clips and alternate openings

Choose a beat under **Series**, select **Short clip** or **Alternate opening**, and save the plan. Once it is approved for reuse, choose **Edit video segment**. The opening is a standalone segment you can use in an editor. The original episode stays intact.

1. Set the absolute start and end in milliseconds. The selection must fit inside the beat and last 1–60 seconds. **Render segment** saves a private MP4 for this entry. Rendering a replacement clears its previous approval.
2. Choose **Preview rendered video** for a [silent, scrubbable preview](workspace-examples/publisher-clip.png) sampled at four frames per second. **Play full video in FFplay** opens [the actual rendered file](workspace-examples/publisher-player.png) with its audio when present. Press Q to close the player. Full playback is optional and requires FFplay on PATH.
3. **Approve this render** records local approval for the exact output digest, source entry and range. **Export approved MP4** checks the saved approval, current workbench access, source video and transcript, and copied bytes. It writes a new file under the project root without overwriting an existing file. No upload or publication is authorized.

The renderer uses local FFmpeg with libx264, the first video stream and optional first audio stream encoded to AAC. It fits the image within 1920 × 1920, preserves proportions and omits source chapters and metadata. The 20-second process deadline and 64 MiB output cap can require a shorter selection. The current editor trims a single beat. Compositing, vertical reframing and inserting an opening into a longer sequence remain external editing tasks.

The isolated desktop trimmed Type to 12000–18000 ms, reopened the saved render, sampled it, played it in FFplay, approved it and restarted before [exporting the short](workspace-examples/publisher-video-export.png). FFprobe verified 144 H.264 frames at 1280 × 720 over 6.000 seconds. The private render and exported file shared SHA-256 `4f29b508ef245b86f853bf1d4d84d9565f97d8ed3ec514595af9d0789f612bc5`. The release and script records remained byte-identical. The integration fixture exercises a separate four-second opening, invalidation on replacement, disabled access, altered source and render bytes, and duplicate export refusal.

### Caption and localization tracks

In **Series**, select a beat and create a **Caption correction** or **Localization task**. Approve the plan for reuse and choose **Edit timed captions**. Each entry has its own private track. Create another entry for a second language.

- The selected beat supplies the editorial context. The editor contains the full transcript as plain-text SRT, including when the source was WebVTT. Enter a language code and edit the cue text by hand. Keep every cue number and time range. Saving requires at least one changed cue and a serialized record under 900,000 bytes.
- **Save track draft** stores the text separately. **Review saved track** shows the [full timed text and language](workspace-examples/publisher-track-review.png). **Approve this track** binds local approval to those exact contents and their original evidence. Saving an edit clears that approval.
- **Export approved SRT** writes a new file named `captions-<language>-<revision>.srt` in the project root. QT checks package access, source media, entry status and the stored approval. Existing files are preserved. Closing the source entry prevents further exports. An exported file already on disk stays there.
- The original transcript and episode release remain independent. Selecting a track for distribution requires separate release review and authorization. No translation service or upload runs here.

The [Field Notes desktop run](workspace-examples/publisher-track-export.png) edited the Type cue, approved the English track, restarted and exported it. FFprobe reported three 12-second packets at 0, 12 and 24 seconds. The source transcript retained its original digest. Both the release and authoring records were byte-identical. The integration fixture also exercises a partial French localization, stale saves, timing changes, language changes, changed evidence, revocation and no-overwrite behavior.

### Independent derivative release reviews

After approving and exporting a segment or track, open its **video release draft** or **caption release draft** from the same editor. Each series entry has a separate private record. A video draft targets a new private video and includes a channel, title, language, description, credits, audience and altered-content choices. A caption draft targets an existing video ID on a channel and uses the exported language. IDs are entered manually and remain unverified locally.

**Save separate release draft** stores the metadata. **Review saved release** shows the [exact destination, settings and exported file digest](workspace-examples/publisher-derivative.png). **Mark this release reviewed** records a local receipt. It grants no upload, attachment, scheduling or publication authority. The episode’s upload command cannot consume these receipts.

The host checks the entry, workbench generation, approved output revision, source episode, original video and transcript, and exported file before saving a review. A new export revision requires a fresh draft save and review, even when its metadata stays the same. Editing metadata clears the current review while keeping its history. Each local receipt retains the reviewed metadata, evidence, timestamp and revision.

The isolated Field Notes run reopened the approved six-second Type segment and saved a separate private-video review. [The receipt survived restart](workspace-examples/publisher-derivative-history.png). Editing the title removed the active reviewed state. The loopback fixture added a caption review after completing a simulated private upload. The original release and upload job remained byte-identical, and the episode uploader refused the caption review revision. No external service was contacted.

## Local manual workflow

Open the existing [Publisher workbench](workbench-sdk.md#prepare-a-video-release). **Script & shots** works before preparing a cut. Enter an audience promise, add beats and give each a title, script, estimated duration, local source file and shot list. Alternatively use **Start from timed cues** on an empty plan after preparing a cut. This copies at most 100 cues without a model request. Move the planned beats independently of their assigned cut cues. The matched range on a beat applies to its captured shots. **Save reviewed script** checks local source files and stores a versioned plan in host storage. It leaves the release draft alone.

Prepare the video and timed transcript in **Files**. **Final-cut review** shows planned starts and actual cue ranges. Click the range to inspect its opening frame. Record the wording decision and visual finding, confirm any reordering and approve the proposed chapter starts. **Approve cut review** saves the cue evidence and decisions. **Copy approved chapters to metadata** checks the files and review again and replaces the editable chapter list. Save the release draft to keep those edits. Reopening a reviewed cut checks the source references before showing the approved state.

Use manual cue numbers or review the local matches below. Final-cut review compares the entire cue unless the first line matches the beat title. Use at least three beats assigned to distinct, chapter-eligible cues. Coverage is limited to those matched cues. Frame inspection is manual. A single frame cannot establish whether a demonstration appears elsewhere. Separate shot assets, continuous playback, approximate wording across multiple cues, model suggestions, importing scripts and comparing alternate edits remain open. Prior reviews retain their evidence and decisions, not a copy of earlier media.

### Open a saved source and check shots

In **Script & shots**, select a beat and choose [Open source](workspace-examples/publisher-beat-source.png) beneath the project path. In **Final-cut review**, select the source filename beside the time range. Save the reviewed script first if you changed the path. QT opens the saved text file in the normal project editor. The episode and selected beat stay in Publisher. A changed file or an unsaved editor buffer prevents a stale jump. A missing source on another beat does not prevent checking this one.

Mark a shot **Required** to track a promised image or demonstration. Expand [To check](workspace-examples/publisher-required-shot.png) for missing required shots, pickups and beats without a source path. Select an issue to return to the beat. Capturing a required shot clears its missing-shot reminder. The check identifies missing paths only. Authors still need to verify the claims against the linked evidence.

Save the plan after changing a requirement. Required shots carry their flag into production sheets. Older shots retain their existing status and default to optional. A new script revision requires a fresh cut review. The cut comparison calls out missing required shots and pickups so the author can decide whether to revise the plan. Neither action authorizes a release.

The private Linux Field Notes checks used `sdk/check-publisher-source.py QT OUTPUT QT_CLI`. Add `--cut-fixture DIR` with the directory generated by `sdk/fixtures/publisher/build.sh` to exercise the [final-cut comparison](workspace-examples/publisher-cut-source.png). The first check loaded an older plan, followed a missing-shot reminder, cleared it after capture and verified stale-source and unsaved-buffer protection. The second confirmed the warning and opened the original transcript beside the comparison. Neither check used a provider.

### Match beats to cut

Prepare the finished cut, save the reviewed script and choose **Script & shots → Match beats to cut**. Each row shows the current cue number, planned line and best matching timed text. Read the quote before changing the assignment.

- **Exact words** compares the ordered words, ignoring case and punctuation. A matching first-line title allows comparison with the body alone. Otherwise QT keeps wrapped lines together.
- **Similar words** requires at least two distinct words in common and a Sørensen–Dice coefficient of at least 0.60 on the two word sets. A matching title slightly increases the score.
- **Title only** means the first line matches the beat title but the wording needs manual review. Ties and missing matches require manual assignment in the script.

Choose **Use cue** on each correction. For a swap, check both rows to resolve the duplicate. **Apply to script draft** rechecks the saved plan, source references, episode, cut and transcript under the current package grant. Review the edited cues and choose **Save reviewed script** separately. Beat order, shot identity, prose and release metadata stay intact. The comparison runs locally and cannot establish visual coverage or approve the cut.

**Isolated desktop verification.** Saved the Field Notes script with Grid on cue 2 and Type on cue 1. After restart, preparing the same cut and checking Grid alone produced a duplicate warning and disabled Apply. [Selecting both corrections](workspace-examples/publisher-alignment.png) resolved the swap. Colour matched by title only. Applying left the saved record byte-identical. Saving changed only the two cue indices and record version. After a second restart, [Final-cut review](workspace-examples/publisher-aligned-cut.png) showed Grid at 00:00.000, Type at 00:12.000 and the single accent at 00:24.000 against the planned two. The release remained unapproved.

The host fixture also exercises Type before Grid in script order, a concurrent save, an edited brief, same-path media and transcript changes, package disable, conflicting choices, and preservation of shot IDs and status. The matcher fixture covers punctuation, ties, missing evidence, wrapped captions and changed wording. Similar wording and title-only suggestions use individual cues.

### Beats spanning several captions

Use **First cue** and **Last** in Script & shots to set an inclusive range. For an automatic suggestion, **Match beats to cut** follows an exact sequence of words over up to eight captions. A gap greater than two seconds stops automatic extension. If a line changed or a longer pause belongs to the same beat, set the range manually.

The first caption determines the chapter and opening frame. The latest caption end determines the exclusive end of the beat, even when a shorter caption overlaps another within that beat. The interval includes the pauses between those captions. Applying a match and approving a new cut both require non-overlapping beat times. The saved script revision includes each range. A single cue retains the original serialized format.

Final-cut review compares the combined wording. The author can still open individual frames from Transcript. Review history retains the time range and quotes up to 4,096 UTF-8 bytes of the cut text per beat. Longer quotes are marked as excerpts with their cue numbers. Private notes, Blender feedback, exported markers and series footage all use the same interval.

**Split-caption verification.** On isolated Linux, reopened the existing three-beat Field Notes plan and prepared the same cut with [five captions](../sdk/fixtures/publisher/split-cards.srt). The [local comparison](workspace-examples/publisher-split-matches.png) joined Grid’s two captions across a 250 ms pause and Type’s two consecutive captions. Colour remained a title-only match. After applying the choices, the saved script was byte-identical until Save. The revised script preserved every field except the cue assignments.

Checked the [Type frame and wording](workspace-examples/publisher-split-review.png), approved review v4 locally and restarted. Preparing the five captions again restored chapter starts at 0, 12 and 24 seconds. The production sheet recorded zero-based ranges 0–1, 2–3 and 4. Blender 5.3.1 opened the sheet, preserved frames 1, 289 and 577, and rejected a shifted marker. A test note at frame 481 came back [on Type at 00:20.000](workspace-examples/publisher-split-feedback.png), in the second caption. Saving retained the correct beat ID and time. No release approval or upload was involved.

### Same-episode verification

Ran the registered Publisher in QT on isolated Linux Xvfb at 1320 × 880. The video SHA-256 was `8f67183b6fe2c088efce1282f69884ade1cd0621eb8c96905f01930855cd5340`. The original timed text SHA-256 was `6857cca71d2b456bdb6bcdd44ea401666ef98fbc48daabeb45f70b3f7479d21e`.

1. Seeded the script from the fixture, moved Grid behind Type, gave Colour a separate brief reference and scripted two accents. Added the comparison slide as a pickup and moved it ahead of the captured title shot within Grid. Restart restored the [plan and shot order](workspace-examples/publisher-script.png).
2. Inspected the opening frames at 00:00, 00:12 and 00:24. The [comparison](workspace-examples/publisher-comparison.png) showed the reversed Grid/Type order and quoted the single accent at 00:24–00:36. Checked the fixture construction and [recorded the missing comparison pickup](workspace-examples/publisher-decisions.png), accepted the order and confirmed timing separately.
3. Restart restored the [cut review](workspace-examples/publisher-cut.png). Copied the timing into release metadata, saved a draft and reopened [Grid at 00:00, Type at 00:12 and Colour at 00:24](workspace-examples/publisher-chapters.png). Release approval was absent. No Google connection was needed.
4. Independently changed a byte sequence in the [video](workspace-examples/publisher-stale.png), the transcript and the brief. Each prevented handoff. An unsaved script edit hid approval and requested a fresh script review. The real-media test also checks a saved script revision, two-manager conflicts and unapproved timing. Restored the original files.
