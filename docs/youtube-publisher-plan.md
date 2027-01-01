# YouTube Publisher for QT

The first release takes **one finished local video** from a timed transcript through a reviewed private upload. The project keeps the video, transcript, metadata, thumbnail and upload receipt together as one release. Each remote action has an explicit approval tied to the selected channel and the reviewed files. Scheduling and public release follow after the private workflow is verified.

## Y1 · Assemble and review one release

Register a separate YouTube Publisher workbench with an **Episodes** list, a **Review release** action and a host-rendered release panel. Start with one video from the current project, a supplied timed transcript, and an optional supplied thumbnail. Use the episode list for status, the transcript for seeking to evidence, and the release panel for the exact fields and assets under review. Use an available local player or project media preview for source inspection. Keep this workspace independent of Novelist. [Workbench SDK](workbench-sdk.md)

- Record a project-qualified episode ID, the video revision or immutable staged artifact, the timed transcript, optional thumbnail, target channel and release revision. Keep the video and caption language visible. Import a timed SRT or VTT and validate ordering, malformed cues and timestamps against the finished cut.
- Use the transcript to draft editable title, description and chapters, with each suggested chapter linked to a cue. Show the selected provider and exact transcript text for approval before sending it. Keep manual metadata editing available locally. Validate chapter rules, metadata fields and thumbnail dimensions or format against the target. Offer explicit audience and altered-content disclosure fields, credits and an exact preview of the selected assets. [YouTube chapters](https://support.google.com/youtube/answer/9884579) · [Video fields](https://developers.google.com/youtube/data/reference/rest/v3/videos)
- Save reviewer choices and proposed alternatives with the release. A changed video, transcript, thumbnail, channel or metadata invalidates approval for the earlier revision. Prepare and Review work locally. A distinct **Approve private upload** action authorizes the exact release revision and included asset operations.

**Acceptance.** Use one original finished test clip with three valid chapter segments, a timed transcript and a small thumbnail. A fixture provider drafts metadata from the approved transcript. Edit one chapter and the title, inspect their sources, restart, and recover the reviewed release. Changing the source cut or moving a cue outside its duration requires review. Preparing and reviewing the draft make zero YouTube calls.

## Y2 · Authorize the channel and upload privately

Add a host-owned Google connector through desktop OAuth. Use the system browser and a loopback callback. Show the connected channel name and stable channel ID before approval. Grant scopes for the selected operations and offer the extra caption permission explicitly when needed. Keep Google tokens and resumable session URLs in protected host storage. Give the package typed, project/channel-scoped host calls. [Google desktop OAuth](https://developers.google.com/identity/protocols/oauth2/native-app) · [Upload scopes](https://developers.google.com/youtube/data/reference/rest/v3/videos/insert) · [Caption scopes](https://developers.google.com/youtube/data/reference/rest/v3/captions/insert)

- Reuse QT's capability, approval and Activity Dock patterns. The host owns a durable upload job linked to the reviewed project, channel, privacy, release revision and immutable video bytes. Revalidate that binding when queuing, resuming or running an approved asset operation. Show upload progress, processing, incomplete assets and the confirmed result in the Activity Dock and episode panel. [Capabilities](../crates/qt-core/src/capabilities.rs) · [Decision authority](../crates/qt-core/src/decisions/authority.rs) · [Activity journal](../crates/qt-core/src/activity/journal.rs)
- Create the upload with `privacyStatus=private` and omit scheduling. Resume the same session from YouTube's acknowledged offset after interruption. Persist the returned video ID and verify its channel and privacy through a fresh API read. Treat an ambiguous completion as a reconciliation state. Confirm the existing upload before creating another. Keep retryable assets linked to that video ID. [Resumable upload protocol](https://developers.google.com/youtube/data/guides/using_resumable_upload_protocol) · [Video status](https://developers.google.com/youtube/data/reference/rest/v3/videos)
- Upload the reviewed thumbnail and timed captions when selected and authorized. Report per-asset results independently from processing and privacy. An asset retry targets the same private video and the approved asset revision. A receipt records the channel ID, video ID, approved release revision, reported privacy, processing state and asset outcomes. [Thumbnails](https://developers.google.com/youtube/data/reference/rest/v3/thumbnails/set) · [Timed caption upload](https://developers.google.com/youtube/data/guides/implementation/captions)

## Y2a · Verify one reviewed private upload

**Repeatable acceptance test.** Use the same finished video and transcript from Y1. Run the full episode workflow against a local mock YouTube service. Verify that review creates no upload, approval sends the reviewed bytes and metadata with explicit private status, an interrupted upload resumes at the acknowledged offset after restart, and one successful creation produces one video ID. Exercise a stale release approval, channel change, revoked package or account, an ambiguous final response, a mismatched remote channel or privacy status, and failure of a caption or thumbnail after video creation. Confirm that stale approvals stop remote writes, unexpected remote state blocks the verified receipt, and asset retries target the original upload. Seed mock credentials only in the isolated test environment.

**Live acceptance run.** Use an original test video and a deliberately selected authorized YouTube test channel. In QT, import the video and transcript, review and change one proposed field, choose the optional assets and approve the private upload. Wait for processing and verify the final video through a fresh owner-authorized API read and in YouTube Studio. Confirm the correct channel and video ID, `status.privacyStatus=private`, no scheduled `status.publishAt`, reviewed metadata, and each selected caption or thumbnail. Reopen QT and confirm the receipt points to that same private video. Record redacted evidence and distinguish the mock result, an upload still processing, and live completion. This check remains open until the actual YouTube video is verified. [YouTube video fields](https://developers.google.com/youtube/data/reference/rest/v3/videos)

## Y3 · Repeatable episode packaging

Add channel and series templates for tone, descriptions, credits, approved examples and recurring review fields. Preserve authored templates when drafting, add candidate thumbnail frames and caption corrections with exact timestamps, and support separately reviewed localizations and alternate packaging. Add a queue of episodes without shared approvals. Verify that two videos can prepare in parallel and that changing one release leaves the other's assets, channel and approval independent.

### Picking a thumbnail

After preparing a cut, open **Transcript → Choose a thumbnail from the cut**. Each page shows up to three frames at the exact start times of transcript cues. Select an image or timestamp to read the cue and see a larger preview. The preview comes from the same PNG that QT will write. QT keeps the aspect ratio, limits the image to 1,920 pixels per side and requires a width of at least 640 pixels.

**Save and use frame** creates a new PNG at the project root. Choose a different name if the file already exists. The episode remembers the cue, time, video revision, transcript revision, output hash and version privately. After restarting, prepare the same cut and choose **Use saved choice**. If the source or image changed, select a fresh frame. Editing the file field and preparing again lets you review the proposed release. Existing release records and upload authority stay separate.

On isolated Linux the [Field Notes comparison](workspace-examples/publisher-thumbnail-candidates.png) showed Grid, Type and Colour at 0, 12 and 24 seconds. Selecting Type created a new PNG. [Reopening the episode](workspace-examples/publisher-thumbnail-reopened.png) restored its time and name. Explicit reuse preserved the saved record and file hash. The original video and captions stayed byte-identical and no release or provider request was made. The media fixture also compared the decoded PNG against the preview, including a square cut, and exercised conflicting versions, source drift, grant loss, episode isolation and no-overwrite behavior.

Run `python3 sdk/check-publisher-source.py <qt> <output> <qt-cli> --cut-fixture <fixture-directory> --thumbnails` with the Field Notes test media, FFmpeg and the isolated display dependencies.

### Independent packaging

For another full-length release proposal, create a named episode with the same source video and transcript. Choose a thumbnail, write its own title and description, and review it separately. The local queue test preserved the first episode’s release and mock upload job byte for byte. The second review had no upload approval.

Use the [caption and localization editor](youtube-authoring-plan.md#caption-and-localization-tracks) for text corrections and translated captions. A partial French test translation changed Grid to Grille while preserving every cue boundary. Its independent local release review reopened successfully. Changing the track invalidated that review and preserved the English approval. These tests exercise packaging locally. Live receipt verification and remote distribution have their own gates.

## Y4 · Scheduling and publication

Add a separate explicit approval for publishing or scheduling an existing video. Show the target channel, remote video ID, visibility and future date with the local time zone and UTC. Recheck the current remote state and eligibility before scheduling, and reconcile changes made in Studio before applying metadata. Show Studio handoffs for title/thumbnail A/B experiments and other Studio review steps. Verify that ordinary private-upload approval cannot schedule a release and that past or stale schedule requests leave the video private. [YouTube scheduling fields](https://developers.google.com/youtube/data/reference/rest/v3/videos) · [Studio A/B testing](https://support.google.com/youtube/answer/16391400)

## Y5 · Learn from published episodes

Connect a separately authorized read-only analytics view. Match watch time and retention to the released video ID and display the data window and timestamped segments. Let the model turn an observed change into a cited suggestion for the next episode. Save a channel preference only after creator review. Verify comparisons across episodes, missing or delayed data, and that analytics access cannot change a release. [Channel analytics and retention](https://developers.google.com/youtube/analytics/channel_reports)

## Local transcript fixture

Run `sdk/fixtures/publisher/build.sh target/publisher-cut` from the repository root with a new output path. The script uses FFmpeg with libx264, drawtext and DejaVu Sans, followed by ffprobe. It generates a silent 36-second, 1280 × 720 video, a PNG thumbnail and a copy of the [timed transcript](../sdk/fixtures/publisher/title-cards.srt). The [three title cards](workspace-examples/publisher-title-cards.png) change at 0, 12 and 24 seconds. No credentials, provider or upload are involved.

The [local parser](../crates/qt-extensions/src/workbench/publisher.rs) accepts numbered UTF-8 SubRip or plain WebVTT. It validates cue times against a supplied cut length. [WebVTT](https://www.w3.org/TR/webvtt1/#webvtt-cue-timings) captions can overlap when start times remain ordered. Cue settings, markup and non-cue blocks require further support. Each revision binds the raw bytes, format and duration. Even a same-duration replacement cut still needs its own media hash in the release review.

Chapter titles refer to cue positions in that revision. The renderer checks whole-second timestamps, including the duration from the final timestamp to the end of the video, against [YouTube’s chapter requirements](https://support.google.com/youtube/answer/9884579). This is a local preparation step. It does not create or authorize a release.

## Episode queue

The selector above **Release** lists the current project’s episodes. Choose **+ Episode**, enter a unique name and select **Create**. Select **Refresh episode list** in the menu to discover additions from another window. Existing releases retain their original identifiers and storage under **Main episode**.

Switch episodes freely while preparing a cut. Each keeps its own in-memory draft, worker, previews and channel connection. Save drafts before closing the app or reloading packages. Restart opens Main episode. Select a named episode to load its saved release and script. Activity reports saved jobs by episode before you open them. Preparing a second episode does not approve or start any transfer.

Episode names are display labels. The host uses separate storage IDs for each release, authoring history and private job, even for two cuts at the same project path. **Series** stays shared within the project and checks the entry against its source episode before reuse. The queue supports 32 episodes including Main. It currently supports additions only.

### Queue verification

On isolated Linux the [episode selector](workspace-examples/publisher-queue.png) restored the original cut with its synthetic pending caption check and the grayscale study with a separate saved review. Switching and refreshing the list retained an unsaved title. The Activity menu still showed Main’s video ID from the second episode. The original release and job remained byte-identical.

The loopback test prepared two distinct cuts concurrently, bound a separate private approval to the second channel, rejected cross-episode Start and withdrawal requests, and changed the second episode without modifying the first receipt. It also verified that each episode can reuse an approved series entry from the other and that the original derivative review remains available.

## Channel and series templates

Open **Templates → New template** in Publisher. Enter a channel ID and optionally a series name. Leave the name empty to create channel defaults. The ID identifies the intended destination locally. Connecting and verifying the channel still happen separately. Enter any reusable description, language and credits. Keep tone, an approved example and recurring checks in **Private guidance**. **Approve for reuse** saves a version in this project.

After preparing a cut, select one template, inspect its version and choose **Fill empty fields**. QT fills only blank channel, language, description and credit fields. The selected template replaces any earlier guidance. Channel defaults and named series are separate choices. With guidance attached, transcript suggestions also fill gaps only. **Remove guidance and keep copy** leaves the editable fields in place.

Applying a template returns the local release to Draft. Choose **Save draft** to persist it or reload to discard the change. Editing a template leaves existing episode snapshots unchanged. Use **Refresh** to see changes from another window. A stale preview, mismatched channel or locked upload blocks application. Templates contain no release approval or upload authorization.

### Template verification

On isolated Linux, a template created from Main was applied to the reviewed Type study. It filled the missing credits and preserved the author’s title, description, chapters and disclosure choices. After restart, [Review release](workspace-examples/publisher-templates.png) showed the saved v2 draft and v1 private notes separately from the release copy. The original Main review and simulated upload job retained identical hashes. Host tests also cover stale revisions, a second episode with blank fields, private-note exclusion from the public description, package disable and a locked upload. No account connection was used.

## Review an episode in QT

Install the [Publisher workbench](workbench-sdk.md#prepare-a-video-release) and open its panel in a local project. Use **Main episode** for an existing release or [create a named episode](#episode-queue) for a separate cut.

1. Under **Files**, enter project-relative paths for the video, transcript and optional thumbnail. Choose **Prepare locally**. FFprobe and FFmpeg must be available on the host. Input paths must stay inside the project and cannot use hidden directories or symlinks. The local importer accepts MP4, M4V, MOV, WebM or MKV and plain SRT or WebVTT.
2. Under **Transcript**, choose a [cue time](workspace-examples/publisher-preview.png) or [Preview thumbnail](workspace-examples/publisher-thumbnail.png). Each preview shows one frame. Expand **Exact transcript** to review the source. **Use this transcript for suggestions** enables a deterministic local template. **Draft suggestions** keeps the proposal separate until you choose to apply it. Manual editing always works without the template.
3. Under **Metadata**, enter a title, description, credits, target channel ID and language. Chapters link to numbered cues. Choose whether to include timed captions and supply their language. Answer the audience and realistic altered-content questions explicitly. **Save draft** records work in progress and clears the previous review. The draft and proposal stay in the host's private workspace registry. Save changes before closing or reloading the package.
4. **Review release** shows the composed description, chapters, selected files, declarations and unverified target channel. **Source revisions** shows the episode and file digests. **Save local review** rechecks the files and records the exact release revision. Use the stable channel ID. The field stays unverified until you explicitly connect.

A changed source, disabled package or stale saved version prevents a review from replacing the earlier record. **Reload** reads the saved version after confirmation. On restart, QT probes the sources before restoring the reviewed state. Changes made externally while the form is open are checked again when saving. Re-reading large cuts can take time. Preview and hashing run off the UI thread.

### Local verification

Set `QT_PUBLISHER_FIXTURE` to the absolute directory created by the build script and run `cargo test -p qt-extensions workbench::publisher`. The media-dependent branches need the fixture to exercise FFmpeg and the two-manager review workflow.

On Linux Xvfb, prepared a copy of the 36-second cut with the original transcript and PNG. Applied the template, [edited the title and chapter two](workspace-examples/publisher-form.png) and selected English captions. [Disabling the package](workspace-examples/publisher-disabled.png) and [changing the video bytes](workspace-examples/publisher-changed.png) both prevented the first save. Restoring the original inputs allowed review. [Restart](workspace-examples/publisher-restore.png) restored version 1 and both the proposal and edited fields. A [title edit](workspace-examples/publisher-retitle.png) changed the release revision. A [one-millisecond overrun](workspace-examples/publisher-overrun.png) prevented re-review. The saved version was unchanged. The test used an invented channel ID and no remote service.


## Private transfer and recovery

For an authorized test only, configure a Google desktop client in the host environment with `QT_YOUTUBE_CLIENT_ID` and `QT_YOUTUBE_CLIENT_SECRET`. Keep these outside the project. Open the [reviewed release](workspace-examples/publisher-connect.png) and select **Connect YouTube**. The host uses [desktop sign-in](https://developers.google.com/identity/protocols/oauth2/native-app) with a browser, PKCE and a short-lived loopback listener. The selected operations require upload and read-only access. Including captions requires a separate checkbox for the broader [YouTube management permission](https://developers.google.com/youtube/v3/docs/captions/insert). Access tokens stay in memory. Disconnect drops the local connection. Reconnect after restart or token expiry.

Check the connected name and exact channel ID against the reviewed target. **Approve private upload** saves a single private job for the selected operations. **Start approved upload** transfers the reviewed cut. The host checks the package, saved review and channel again. It stages a temporary copy of the video and compares its digest. Allow disk space for that copy. The private job stores the [resumable session](https://developers.google.com/youtube/data/guides/using_resumable_upload_protocol) outside the project. Only progress and receipt fields reach the UI. No upload starts on launch.

Use **Resume or reconcile** to query the existing session after interruption. Once the video ID is known, retries use that same ID. **Check existing video** refreshes owner, private status, absence of a publish time, reviewed metadata and processing. Completed processing permits pending approved assets. The Activity menu shows saved upload status across open projects. Inspect the episode for detailed errors. Ambiguous session creation requires manual investigation. A lost caption reply starts a read-only check of the existing video on the next attempt. Each episode supports one current job.

### Locate moved files for an existing upload

If a transfer already has a resumable session or video ID and the source paths change, open [Episodes → Files → Locate reviewed files](workspace-examples/publisher-locate.png). Expand **Original paths** to check what was reviewed. Enter the current project-relative paths and select **Check and use for this upload**. **Prepare for local editing only** leaves the upload unchanged.

QT requires the original bytes for the video, transcript and any selected thumbnail. Keep their original extensions. A re-encoded cut or edited subtitle file cannot resume the transfer. The host checks the project, package, saved review, file hashes, duration and transcript revision. It saves verified locations in the private job without copying files, rewriting the review, changing episode identity or contacting YouTube. To return to the original paths, repeat the check with those paths.

[Review release](workspace-examples/publisher-relocated.png) shows the current paths alongside the original release revision. Reopening the project rechecks the files. Reconnect and resume explicitly. The transfer checks the selected copies again before using them. A window showing earlier locations must reload. For an approval that has not started, use **Withdraw approval** instead. A lost initiation reply with no known session still requires investigation.

The loopback run interrupted the 36-second upload after 4,096 bytes, moved all three files, and reopened the project. Altered files, omitted artwork, paths outside the project, renamed media formats, stale location selections and disabled access failed. Editing the linked transcript before resuming stopped the transfer before a status query. With the original content restored, the service received the exact video once, the thumbnail once and one accepted caption track. Switching back to the original paths preserved the same video ID and unchanged release file.

The isolated desktop used a synthetic job pending caption verification. After the transcript moved from `cut.srt` to `new.srt`, the new location survived restart alongside the original review version and video ID. Selecting a changed transcript displayed a file-specific error and retained the verified location.

### Recover a caption receipt

When [Activity shows Caption check pending](workspace-examples/publisher-caption-recovery.png), open **Episodes → Review release**. Connect the reviewed channel with caption permission and choose **Check existing captions**. The percentage measures video bytes. A full bar can still have a pending caption check.

QT checks the saved review and source files, connected channel, video ownership, unscheduled private status, metadata and processing before inspecting captions. It uses the YouTube [caption list](https://developers.google.com/youtube/v3/docs/captions/list) for that video and requires one [serving, non-draft standard track](https://developers.google.com/youtube/v3/docs/captions) named **QT captions** in the reviewed language. A previously returned track ID must match. QT [downloads that track as SRT](https://developers.google.com/youtube/v3/docs/captions/download) without translation and compares every cue’s text, start and end against the reviewed transcript. It accepts equivalent line endings. It keeps the downloaded text in memory and records the verified track ID locally.

A missing, ambiguous, changed or processing track stays pending. Inspect the track in YouTube Studio, then check again. If YouTube changes cue boundaries or formatting during conversion, QT can leave a valid track unresolved. After an uncertain response, repeated checks cannot create another track. An explicit insert rejection remains eligible for a retry. **Check existing video** also rechecks captions on a previously verified release.

### Withdraw an unstarted approval

In **Episodes → Review release** or **Files**, choose **Withdraw approval…**. Check the channel and review version, then select **Keep approval** or **Confirm withdrawal**. Files remains available if the video, captions or thumbnail has moved. Withdrawal is local and preserves unsaved form edits. Restore or replace the files, prepare the episode and save a fresh local review. A new private approval and a separate Start are required even for an identical cut.

The host serializes withdrawal against transfers, checks the live project and package grant, and compares the displayed job with the saved one. It records withdrawal in the job file and requires a newer saved review version before accepting a replacement. A stale window cannot start or withdraw the replacement. The saved release stays locked in all windows while a job is active.

The withdrawal option ends when QT records that it is starting a session. A missing initiation reply can leave a job at zero bytes with no known video ID. Keep that job for investigation. Withdrawal cannot delete a remote video, discard a resumable session or reset caption delivery.

The isolated desktop used a local approval fixture for the reviewed 36-second cut. With the transcript removed, **Files** offered both choices. Keeping the approval left it available. Confirming withdrawal preserved an unsaved filename edit. After restoring the transcript and restarting, the unchanged cut required a fresh review. Saving moved the review from v3 to v4 without authorizing a transfer. A second fixture exercised [confirmation from Review release](workspace-examples/publisher-withdraw.png).

### Saved upload status

Open **Activity** to see the [local upload receipt](workspace-examples/publisher-activity.png) before visiting Episodes. Each open project with an active Publisher binding reads its receipt once on a worker, including after **Reload project packages**. The worker checks the current project and package grant. It reads no media and makes no network request. The displayed status reflects the last saved result. Use **Check existing video** in Episodes for a fresh remote check.

On an isolated Linux desktop a synthetic receipt showed **Assets**, the saved video ID and pending captions in Develop. Opening Activity left the receipt byte-identical. Updating the fixture and reloading packages showed **Verified**. Disabling Publisher removed the entry after reload and on a fresh launch. A malformed receipt showed a read error without exposing its contents. The test used no Google account or real upload.

### Loopback verification

With the original local fixture prepared, run `QT_PUBLISHER_FIXTURE="$PWD/target/publisher-cut" cargo test -p qt-extensions workbench::publisher::upload`. The media test requires this variable. It uses a test-only loopback origin and placeholder token. It checks zero creations at review and approval, changed captions, stale review, wrong channel, disabled package, revoked access, interruption after 4,096 bytes, loss of the final response, wrong owner, public visibility, processing and terminal failures, asset retries and a receipt after reopening. It compares the original video, PNG and subtitle contents and checks that only one session was created.

The loopback suite also withdraws an unstarted approval with missing media and checks that stale Start and withdrawal actions fail after reapproval of the same content. A separate mock accepts initiation and drops the reply. The reopened job remains locked at Starting, and the service receives only one creation request.

The caption loopback check drops the response after receiving the approved track. A reopened host rejects missing, duplicate, paginated, draft, nonstandard, processing and failed tracks, a different video, name or language, malformed downloads, changed prose and a one-millisecond timing change. When the matching track becomes available with CRLF line endings it recovers the original ID with one accepted insert. A later ID change blocks verification. The acknowledged response path checks the downloaded cues too. Linux CI generates the original fixture locally before the workspace suite.

The isolated desktop check covered opening the saved review, opting into caption permission and showing a synthetic pending check in Activity and Episodes. The browser exchange, Google service responses, actual video and remote assets remain unverified. Thumbnail verification still relies on the upload acknowledgement. Independent verification of the approved assets on YouTube remains part of Y2a.

### Desktop private upload on loopback

Run the [isolated desktop check](../sdk/check-publisher-upload.py) with an original Field Notes cut and matching SRT in the fixture directory. This is a dedicated Linux debug configuration. A normal binary fails the harness preflight. The temporary launch selects the loopback connector, shows **Local upload test** and checks the project and agent home under `/tmp`. The fixture has no configurable remote address. Normal Google endpoints remain fixed.

```sh
cargo build --locked -p qt-cli
cargo build --locked -p qt-app --features publisher-loopback
env -u DISPLAY -u WAYLAND_DISPLAY python3 sdk/check-publisher-upload.py \
  target/debug/qt target/publisher-loopback target/debug/qt-cli --cut-fixture target/publisher-cut
```

On Linux `ce33b0887650`, a disposable project started with an unreviewed metadata draft. The desktop prepared the original video and transcript and saved the local review. The fixture supplied the sign-in response to QT’s real callback listener and verified the PKCE challenge at the local token endpoint. The test checked the connected [channel and separate approval](workspace-examples/publisher-loopback-approve.png), started the private upload and [resumed after interruption](workspace-examples/publisher-loopback-resume.png). The mock retained 4,096 bytes on the first PUT. It recorded one creation, one range query, private metadata without a schedule and 151,790 uploaded bytes. SHA-256 matched the original clip at `8f67183b6fe2c088efce1282f69884ade1cd0621eb8c96905f01930855cd5340`.

After verification the desktop restarted and [reopened the saved result](workspace-examples/publisher-loopback-restarted.png) for `UCfixture81` and `video81`. The job and both source files stayed byte-identical. Neither test credential was present in the job. This run omitted captions and thumbnail. Restart during interruption is covered separately by the engine tests. Real browser consent, YouTube-side status, metadata and selected assets remain Y2a checks.

Add `--assets` to the same command with `thumbnail.png` beside the video and transcript. Linux debug build `ef8d8efcdff9` selected English timed captions and the additional management permission. After the video resumed, the [thumbnail request failed](workspace-examples/publisher-assets-thumbnail-failed.png). Retry delivered the reviewed PNG once. The mock then accepted a caption track and dropped its response. [Check existing captions](workspace-examples/publisher-assets-check-captions.png) found `caption81` and verified the downloaded cues. There was one video creation, one accepted thumbnail with matching hash, one caption insert and one caption download. The [reopened receipt](workspace-examples/publisher-assets-restarted.png) retained the same private video and caption IDs. No external service was contacted.
