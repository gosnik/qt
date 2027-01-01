# Instagram Author for QT

The first release takes **one three-image carousel** from a brief through editable cards, a caption and accessibility review, then publishes the approved result to a designated Instagram professional test account. A local release package gives the author an inspectable copy and remains useful when publishing access is unavailable. Scheduling, video formats and insights follow the first carousel gate.

## IA1 · Author and review one carousel

Register a separate Instagram Author workbench. Keep the campaign brief and post status beside a swipeable, phone-sized preview. Put caption, accessibility and account review in one panel. Reuse the host-rendered Publisher patterns for project-qualified items, exact asset revisions, author review, package grants and restart recovery. Keep Instagram's post fields and account binding distinct from YouTube releases. [Workbench SDK](workbench-sdk.md) · [Publisher review model](../crates/qt-extensions/src/workbench/publisher/release.rs)

- Start with three supplied images. Record their source and exact prepared file revisions. Let the author order the cards and approve the displayed crop. Use safe local JPEG derivatives where needed and keep the originals. Add a caption and editable alt text for each image. The preview shows the exact ordered media and copy that will ship. [Instagram media reference](https://developers.facebook.com/documentation/instagram-platform/instagram-graph-api/reference/ig-user/media)
- Use the brief and author-selected asset descriptions to propose a purpose for each card, caption options and alt text. Show the provider and exact input before using a model. Treat all suggestions as editable drafts. Allow the creator to complete the same workflow manually. Include any applicable sponsorship or AI-media disclosure in review and show what the selected connection can apply. [Meta content publishing](https://developers.facebook.com/documentation/instagram-platform/content-publishing)
- Save the brief, chosen assets and metadata under an explicit release revision. Export an ordered local asset set with caption and alt text. Separate **Review carousel** from **Approve publication**. A change to prepared assets, order, caption, alt text, disclosure or destination invalidates approval for the previous revision.

**Acceptance.** Use three distinct, cleared-to-share JPEGs and a fixture brief. Draft the sequence and copy, move a card, edit the caption and two alt descriptions, and review the exact final order. Reopen QT and recover the reviewed package. Verify that preview and local export make zero Meta or staging requests. Replace an image at the same path and confirm approval requires review again.

## IA2 · Connect and publish to one account

Start with Instagram API with Instagram Login for the designated eligible professional test account. Verify account identity and the publishing grant. Keep Meta credentials, media staging and API calls in the host. The workbench registers typed author actions and receives status and receipts. Authorize approved media staging as part of the exact publication request. Show the destination account and staging service before approval. [Instagram Login](https://developers.facebook.com/documentation/instagram-platform/instagram-api-with-instagram-login/) · [Content publishing requirements](https://developers.facebook.com/documentation/instagram-platform/content-publishing)

- Bind approval to the project, account ID, release revision, exact media, card order, caption and applicable disclosures. Validate the current pin and account before staging and again before publication. Stage only approved derivatives using time-limited, Meta-reachable URLs. Keep them available for processing and remove them after the transfer and reconciliation window.
- Create one image container per card with its reviewed alt text. Create the carousel container with the approved ordered child IDs and caption. Track the child and parent IDs, status and expiration in a durable job. Use a distinct final publish operation under the same approved intent. Project activity and failures into the Activity Dock. [Carousel publishing](https://developers.facebook.com/documentation/instagram-platform/content-publishing#carousel-posts) · [QT decision authority](../crates/qt-core/src/decisions/authority.rs) · [QT activity journal](../crates/qt-core/src/activity/journal.rs)
- If Meta accepts publication and the response is interrupted, query the parent container and reconcile the existing post before retrying. Treat a published container with an unresolved media ID as awaiting reconciliation. Rebuild expired containers only after verifying the previous attempt's outcome and the still-valid approval. Record the final media ID, account, published order, post link and any verification limits in the receipt. [Container status and expiration](https://developers.facebook.com/documentation/instagram-platform/content-publishing#container-publishing-status)

## IA2a · Verify brief to reviewed publication

**Repeatable test.** Run the IA1 carousel through the registered workbench with a fixture model and a loopback Meta/staging service. Check that only the accepted assets and exact caption and alt text reach the authorized account, that the reviewed order determines the parent container's child list, and that the receipt survives restart. Exercise revoked permission, wrong account, changed order after approval, a rejected card, container expiration and a lost publish response. Verify that only one post is created and that stale authority stops further writes.

**Live gate.** Use the same three cleared-to-share images, or three supplied images expressly approved for the test, and a deliberately chosen professional test account. Start from the brief in QT, change one proposed caption line, reorder cards, confirm per-image alt text, and approve publication to that exact profile. Verify the resulting carousel in Instagram and through the authorized readback. Check the account, photo order and crop, caption, per-image alt text where inspectable, post ID and permalink. Inspect the exact approved alt text sent when the chosen readback cannot expose it and record that limitation. Restart QT and confirm the receipt resolves to the same post. Keep live verification open until the real publication is confirmed. [Instagram media reference](https://developers.facebook.com/documentation/instagram-platform/instagram-graph-api/reference/ig-user/media)

## IA3 · Repeatable campaigns and more formats

Add brief templates, account-specific voice and visual guides, reusable layouts and an independent campaign queue. Turn approved project material, including a selected YouTube transcript, into a standalone carousel outline or a Reel shot list. Add separate review and export surfaces for Reels and Stories, with target-specific captions, covers, accessibility checks and app handoffs where needed. Verify format and account capabilities for each flow. [Meta content publishing formats](https://developers.facebook.com/documentation/instagram-platform/content-publishing)

## IA4 · Calendar and scheduled publication

Add a calendar and a host job that runs at the approved time. Show the account, local time zone and exact reviewed package. Prepare short-lived containers close to the target time and recheck the account, approved revision and current publishing limits. Show failure or reconciliation status without duplicating the post. Verify a changed draft or revoked grant after scheduling, a missed run and a retry after an ambiguous response. [Meta publishing limits and status](https://developers.facebook.com/documentation/instagram-platform/content-publishing)

## IA5 · Learn from published posts

Connect a separately authorized read-only insights view. Tie available reach and interactions to the published media ID and compare eligible posts by format and date range. Let the model propose an improvement grounded in a specific post, then save it to the account guide only after author approval. Verify missing metrics, stale access and independent accounts. [Instagram Insights API](https://developers.facebook.com/docs/insights/references/)

## Local carousel in QT

Pack and install [Instagram Author](../examples/workbenches/instagram/) following the [SDK instructions](workbench-sdk.md#build-and-activate-a-local-example). Activate the digest in a local project with `instagram.ui`. Reload project packages and open **Panels → Instagram Author**.

Enter the brief, target, caption and disclosure. For each of the three cards, enter a project-relative JPEG and alt text. Use **Move earlier** or **Move later** to move a card with its description. **Square crop** sets the crop position along the longer side. **Preview all three** regenerates the exact square JPEGs. Select thumbnails to check individual descriptions. **Save draft** allows incomplete work. **Review carousel** rechecks the images before saving a local review. **Export carousel** creates a new directory named for that revision with numbered JPEGs, caption.txt, alt.json and release.json. Repeated export cannot overwrite a folder. The package receives no image data or publication permission.

Local limits are three JPEGs of at most 20 MiB and 32 megapixels each, at least 320 pixels on both sides. Output uses EXIF orientation and up to 1080 pixels per side. Each campaign has its own draft in the project’s private package storage. Destination and disclosure are local fields. Manual authoring and local export need no model, Meta connection or staging service.

On isolated Linux, activated the package, entered three synthetic square studies, moved card C ahead of B, edited all descriptions and caption, saved and restarted. Reviewed the prepared sequence, restarted again, selected the [restored third card](workspace-examples/instagram-reviewed.png) and exported. The ordered image hashes matched release.json and the descriptions followed the reordered images. Non-square crop, stale window, same-path replacement, symlink refusal and package disable were checked separately in the Rust suite.

### Campaigns and guides

Open **Campaigns** to switch carousels or create a named draft. **Main carousel** keeps the original draft, review and receipt. The picker supports up to 32 carousels including Main. Switching keeps unfinished edits in memory. Use **Save draft** before closing QT or reloading packages. Reopen a saved campaign from the picker. The same photos and caption in two campaigns still produce distinct reviews, exports and publication records. Creating a campaign starts no upload.

Enter the destination exactly as you want it recorded, then open **Guides → New guide**. The destination is a local label until separately verified. Each guide starts with the current brief and private card purposes. Add voice and visual notes for reference, then save it for other campaigns in this project with that destination. The project supports up to 64 guides within a 512 KiB library. [Preview the proposed changes](workspace-examples/instagram-guide.png) and choose **Fill blank fields**. Authored text, crops, image order, captions and alt text stay intact. Review and save the draft separately. The copy assistant can see a copied brief only through the existing request review. It receives neither private direction nor card purposes.

To reuse framing, choose **Include current crops** when creating or editing a guide. This stores three horizontal and vertical positions, indexed by card order. **Fill blank fields** ignores them. Inspect the [crop comparison](workspace-examples/instagram-layout.png) and choose **Apply crop layout** separately. Only the longer side of each photo moves. Regenerate the preview to check the result before saving a review.

With Publisher and Instagram Author active together, use **From episode transcript** under Card purpose. Select an episode with a current local release review. Check the title, revision and three timed cues. Pick different cues in increasing order if needed. Long transcripts use direct cue numbers. **Fill blank purposes** copies each chosen cue as a single line into an empty private card purpose. Existing purposes win. QT rechecks the source, saved draft, campaign and both package grants. The result is an editable copy. It does not follow future changes, transfer publishing approval or call a model.

On an isolated Linux desktop, `sdk/check-instagram-purpose.py --guides` saved a guide, previewed the preserved brief and proposed second purpose, applied it and reopened the guide after restart. The loopback copy request contained only the approved brief and selected description. The public export excluded the private notes. Rust checks covered stale versions, campaign removal, grant loss and independent receipts for identical carousels. The separate `--campaigns` run preserved unsaved changes in both forms, shared the matching guide and [restored the named draft](workspace-examples/instagram-campaign.png) and Main after restart. The `--layout` run transferred the first crop at 12.5% across and 84% down without altering the other fields or Main. These two checks issued no model requests.

The [Field Notes handoff](workspace-examples/instagram-outline.png) used `sdk/check-instagram-outline.py` to create a real Publisher review and select Grid, Type and Colour at 0, 12 and 24 seconds. The saved purposes matched all three cues. The release record and original transcript were unchanged. No upload job was created. Live account and additional format gates remain open.

### A Reel shot list from a reviewed episode

In Instagram Author, open **From episode transcript**, choose the reviewed episode and check the start, end and spoken words of each cue. Select three in order, then **Create Reel shot list**. Each campaign has one independent copy. To return to it, choose **Reel shot list** in that campaign. Changes to the episode after copying leave the production notes intact.

Choose each shot to write its visual direction and accessibility notes. Add one caption for the Reel. **Save shot list** accepts partial work. **Review shot list** requires a saved caption and both directions for every shot. **Export shot list** writes the displayed text to a new `reel-shots-<digest>.txt` at the project root. Anyone with project access may read it. The campaign, account, private source identifier, paths and approvals stay out of the export. The spoken words and author-entered text are included verbatim. Review them before sharing.

QT checks both package grants and the saved revisions at copy time. Later saves and exports check the current Instagram grant and campaign. A second window cannot silently overwrite a newer save. The export refuses changed plans and existing files. The shot list does not render or upload media. A finished cut and a portrait Story have separate review screens below.

The first isolated Linux run lost focus after one letter as the save notice disappeared. Stable field identities and a persistent status line fixed it. Optimized desktop `53aec1f263b4` then created the Publisher review, copied all three Field Notes cues, saved the six directions and caption, [reviewed the export](workspace-examples/instagram-reel.png) and wrote [these exact production notes](workspace-examples/instagram-reel.txt). Returning to the carousel and reopening Shot 2 restored its fields and caption. The carousel, transcript and Publisher record stayed byte-identical. The test observed no model request or publication job. The separate fixture-backed Rust check covered grant loss, campaign mismatch, stale versions, a changed preview and refusal to overwrite.

To reproduce, supply three synthetic JPEGs named `a.jpg`, `b.jpg` and `c.jpg` in the images directory. Use a fresh output directory per run. Omit `--reel` to check the carousel path.

```sh
bash sdk/fixtures/publisher/build.sh target/reel-cut
QT_PUBLISHER_FIXTURE="$PWD/target/reel-cut" cargo test --locked -p qt-extensions --lib reviewed_cues_are_scoped_private_and_rechecked
env -u DISPLAY -u WAYLAND_DISPLAY python3 sdk/check-instagram-outline.py target/release/qt target/reel-proof target/release/qt-cli target/reel-cut "$IMAGES" --reel
```

### Review a finished Reel

In **Instagram Author → Prepare Reel**, enter project-relative paths to a finished portrait MP4 and a UTF-8 SRT timed to that cut. Choose the cover in seconds, for example `2.500`. A blank time uses the first frame. Enter the caption and a description of the selected frame. This form is temporary. It doesn't require YouTube Publisher or a shot list. The saved production notes and carousel stay separate.

**Review Reel** shows the generated JPEG, cover time, dimensions, duration, cue count, caption and description. Hover over the dimensions for the video hash. Open **Timed subtitles** to check the exact text and timings. **Play Reel** opens the original cut in FFplay. The separate SRT is for review and handoff. It isn't burned into the video or displayed by the player. Use **Edit Reel** to change a field and review again.

**Export Reel** creates a new `reel-<revision>` folder in the project. It contains only `reel.mp4`, `cover.jpg`, `captions.srt`, `caption.txt` and `description.txt`. Both the MP4 and subtitles are copied byte for byte. **The original video metadata travels with the file.** Check it before sharing. Each play and export checks the active package, campaign revision, reviewed cover and copy, exact video hash and subtitles. Existing exports cannot be replaced. Transferring the files to Instagram and checking that the account and media are eligible remain manual. No Meta request or posting approval is created.

The local checks use FFprobe, FFmpeg and FFplay on PATH. QT accepts a single unrotated 9:16 H.264 video with square pixels and optionally one AAC stream. Limits are 2160 × 3840, 512 MiB, two minutes and 256 KiB of SRT. JPEG covers are capped at 1080 × 1920 without upscaling. These are QT handoff limits. They do not establish what an Instagram account can publish.

The isolated Linux run on optimized desktop `9b2f3110b671` activated Instagram Author without Publisher. The [review](workspace-examples/instagram-cut-review.png) showed a six-second, 540 × 960 cut with two cues. [FFplay](workspace-examples/instagram-cut-play.png) showed the opening title. Appending bytes to the MP4 after review [blocked export](workspace-examples/instagram-cut-refused.png) with no destination folder. Restoring the exact bytes allowed one five-file export. The [cover](workspace-examples/instagram-cut-cover.jpg) matched a separate two-second JPEG extraction byte for byte, SHA-256 `065b73ef9d7c9e51962706b243ece80b540c94387f2c5d7fab4db0ee26a46404`. The MP4, SRT and text checks passed. The carousel record stayed unchanged. No model stream, publication or receipt appeared.

The first rotation fixture was unrotated because FFmpeg ignored the metadata flag. The corrected fixture uses a 90-degree display matrix confirmed by FFprobe. The fixture-backed tests refused that file, landscape video, two video tracks, a cover outside the cut, subtitle and video changes, another campaign, a stale campaign version, revoked access and export replacement. The first desktop fixture was silent. The second used synthetic speech.

Run from the repository root using a fresh output directory and the same three synthetic carousel JPEGs as above. The fixture builder needs FFmpeg with `-display_rotation`, libx264 and drawtext.

```sh
bash sdk/fixtures/publisher/build-reel.sh target/portrait-cut
QT_REEL_FIXTURE="$PWD/target/portrait-cut" cargo test --locked -p qt-extensions --lib finished_reel_review_exports_exact_media_and_rejects_drift
env -u DISPLAY -u WAYLAND_DISPLAY python3 sdk/check-instagram-outline.py target/release/qt target/portrait-check target/release/qt-cli target/portrait-cut "$IMAGES" --finished-reel
```

### Reel audio check

The second isolated run used the same six-second cut plus mono 48 kHz AAC narration. The two lines start at zero and three seconds. The harness directed the real FFplay process to SDL’s disk audio driver. In the [quarter-second peak samples](workspace-examples/instagram-audio.json), the first speech interval peaked at 22,341 and the second at 20,549. The three bins immediately before the second cue were silent. Both peak values matched an independent FFmpeg decode. The export preserved the entire narrated MP4 and SRT byte for byte and passed the same media-change refusal. This verifies decoded output and timing at the test driver. It does not test speakers, phones, physical presentation latency or Instagram account eligibility.

Use FFmpeg built with the flite filter for this check. The temporary FFplay wrapper only selects the audio driver and output path for the isolated process.

```sh
bash sdk/fixtures/publisher/build-reel.sh target/narrated-cut --speech
env -u DISPLAY -u WAYLAND_DISPLAY python3 sdk/check-instagram-outline.py target/release/qt target/narrated-check target/release/qt-cli target/narrated-cut "$IMAGES" --finished-reel --speech
```

### Export a portrait Story

Select a card in a saved carousel and choose **Prepare Story**. QT starts from the original JPEG, corrects its orientation and frames it at 9:16. The largest whole 9 × 16 block count that fits the photo determines the crop. Output is capped at 1080 × 1920 with no upscaling. Move the horizontal or vertical slider to position the crop where the original has room. Enter a Story caption and check that the description still describes the cropped image.

**Preview Story** shows the prepared JPEG and both text fields. Choose **Edit Story** to adjust them. **Export Story** checks the campaign version, active grant, source bytes, framing, prepared pixels and copy again. It creates a new project folder containing only `story.jpg`, `caption.txt` and `description.txt`. The text files are for a manual handoff. QT does not attach them to a post, check a real account or send anything to Meta.

[Linux preview](workspace-examples/instagram-story.png) on optimized desktop `fe306a8e5b63` exported a 360 × 640 JPEG and the exact caption and description. The three originals and campaign record were unchanged. In a second run a byte change to the disposable source JPEG after preview [blocked the export](workspace-examples/instagram-story-stale.png) without creating a folder. Restoring the photo, editing the caption and reviewing again succeeded. The same build also passed the carousel and Reel transcript checks. A fixture test checked left and centre crop pixels on a 640 × 320 source, exported JPEG identity, changed descriptions and images, stale campaign versions, revocation and refusal to replace a previous export. Run with three synthetic JPEGs as above. Publisher is unnecessary.

```sh
env -u DISPLAY -u WAYLAND_DISPLAY python3 sdk/check-instagram-outline.py target/release/qt target/story-proof target/release/qt-cli "$IMAGES" --story
```

### Reopen a private Story draft

Choose **Save Story draft** to keep the framing, caption and description for this card in this campaign. Either text field can still be empty. After restarting QT, select the same card and choose **Prepare Story**. A saved copy opens in the editor. Preview again before exporting. An export writes the reviewed files into the project and leaves your private save alone. **Back to carousel** asks before discarding edits. Closing QT loses edits made after your last save.

Drafts belong to card positions. If the carousel was saved again, the image moved, or a different JPEG replaced it at the same path, QT asks how to proceed. **Use saved text and crop** carries the earlier copy to the current image. **Start fresh** centres the crop, clears the caption and takes the current card’s description. Neither action overwrites the earlier save. Review the new framing and description before export. Restore access to a missing or inaccessible photo before opening its Story.

The private record holds a source path and digest, campaign and card identity, framing, text and a draft revision. It contains no JPEG, export approval or upload credential. A second editor cannot overwrite or export a stale copy after another window saves. A reopened editor requires its own review even if the text and pixels match. The output directory stays tied to the content so a fresh review cannot replace or duplicate the same export.

The isolated Linux desktop run used optimized QT `a91b7adb00d2` and the `--story` command above. The first restart [restored both text fields](workspace-examples/instagram-story-restarted.png) without an export button. Changing the source after preview blocked export. After restoring the JPEG, an edited caption went to the 360 × 640 handoff while the private save retained the original caption. A second restart with a replacement JPEG at the same path [required a choice](workspace-examples/instagram-story-changed.png). Reusing the earlier copy produced a [new portrait preview](workspace-examples/instagram-story-new-review.png) without another export. Its mean RGB was (113, 119, 97), matching the replacement’s centre crop. The earlier image measured (199, 156, 108). Reused descriptions need author review.

The Rust regression `story_preview_and_export_are_cropped_reviewed_and_scoped` exercised a partial save, separate campaign and card slots, a second manager, stale writes and exports, invalidated review across sessions, no replacement, changed media, a changed carousel, both recovery decisions and revoked access. The complete fixture-backed Instagram run passed 16 tests with one ignored.

### Browse the prepared sequence

Swipe or drag across the large image, select a thumbnail, or focus the image and press Left or Right. Moving between cards updates the selected thumbnail, JPEG field, alt text and position together. **Move earlier** and **Move later** change the actual order and require another preview.

An isolated Linux session used the synthetic three-colour draft. After local review and restart, a 270-point preview showed all three thumbnails. [Dragging left](workspace-examples/instagram-swipe.png) exposed the red square beside the blue one. [Right arrow](workspace-examples/instagram-keyboard.png) reached the navy square and stopped there. A reverse drag and Left arrow returned to the first card. A 20-point drag kept the current card. A vertical drag scrolled the dock. The review, original JPEGs and earlier export retained their hashes. The gesture run used X11 pointer input. Physical touch and spoken screen reader behavior remain unverified.

### Optional copy assistance

Write a brief and an initial description in **Alt text** for each card you want help with. Open **Suggest carousel copy**, check only those cards and choose **Preview copy request**. Review the destination provider and model, instructions and exact numbered descriptions. **Send copy request** sends the brief and selected descriptions in one isolated text request. If your provider is remote, that text leaves your computer. QT omits image data, paths, crop settings, account, caption, disclosure, unchecked descriptions, tools and chat history.

The assistant offers two caption drafts and a purpose and description for each checked card. Verify visual claims against your own images. Edit any suggestion, select one caption or **Keep caption**, then choose **Replace purpose** and **Replace alt text** independently for each card. **Apply selected copy to draft** changes the working fields. Save explicitly or use **Preview all three** and review the new local release. The **Card purpose** field is a private working note. It follows the image when reordered. Changes require another local review. Notes stay out of model prompts, exported files and publication payloads.

Editing the draft, changing checked cards or switching provider or model clears the request and its suggestions. QT checks the current project grant and saved draft version before dispatch and after completion. An unavailable package, conflicting save or malformed response cannot update the saved draft. Reopen the local image preview after an error if needed.

#### Local model verification

`sdk/check-instagram-purpose.py` used a local provider to edit only the purpose of card 1. [After moving the image](workspace-examples/instagram-private-purpose.png) to position 2 and reloading, the note stayed with the correct image. The JPEGs, caption and accessibility text remained unchanged. Neither the original note nor its revision appeared in the request or the exported copy. JPEG reads use pinned, no-follow project handles on Unix. Other systems validate paths and regular files without the Unix handle guarantee.


An isolated desktop run used the existing synthetic colour studies and an OpenAI-compatible loopback fixture. [Request preview](workspace-examples/instagram-copy-request.png) sent nothing until **Send copy request**. The recorded payload matched the visible instructions and included exactly the brief and descriptions for cards 1 and 3. No tools, images, paths, caption, destination or second card appeared. Disabling the package from another CLI during the delayed reply blocked the result. Retrying while disabled produced no additional request. An invalid reply left the saved review intact. Host tests separately exercised a competing version, unrequested card numbers and a forged selection flag.

The author [edited caption 2 and selected only card 3’s alt text](workspace-examples/instagram-copy-edit.png). Applying left saved revision 2 byte-identical. Explicit save produced unreviewed version 3, with just those two fields changed. After restart, **Preview all three** and **Review carousel** produced [reviewed version 4](workspace-examples/instagram-copy-reviewed.png). Export matched the reviewed caption, three ordered descriptions, revision and all three JPEG hashes. Original files and the earlier export retained their hashes. This run covered local authoring and export. The replay below used this same release.

### Replay an assisted desktop release

Use a disposable project with the synthetic JPEGs, destination `studio` and disclosure `none`. Save the assisted draft, review it and export it from the desktop. Keep the original project location because the release fingerprint covers its canonical path. Point `QT_INSTAGRAM_TEST_PROJECT` at that project and `QT_INSTAGRAM_TEST_REVIEW` at its saved record under the test agent home's `workbenches/instagram/example.instagram.author/` directory. The record contains the draft, version and reviewed digest. It is separate from the exported `release.json`.

```sh
cargo test --workspace --locked --lib replay_reviewed_desktop_export -- --ignored
```

The test activates the registered package in a disposable agent home and checks the supplied review against the actual source bytes. It creates a fresh mock approval for the same revision. Only the loopback adapter can receive those bytes. A lost reply forces readback with a new manager. Repeating the operation must recover the persisted receipt without a second post. The test compares the staged bytes, order, accessible descriptions and caption against the original desktop export.

The isolated desktop’s version 4 passed this replay at revision `9456519126aeaa0b0f9fe2c317b0dc17134130a7ba2fba0fe3f891f3223a775c`. Three ordered JPEGs matched both the manifest and file contents. The mock returned “colour in three frames” and all three descriptions, including the accepted third-card edit. Recovery left one post and one parent. The saved local review and its export stayed separate from the temporary publication job. Live Instagram Login, staging and remote verification remain open.

## Local publication and recovery boundary

Run `cargo test -p qt-extensions workbench::instagram` to exercise the local release and [publication worker](../crates/qt-extensions/src/workbench/instagram/publication.rs). The registered package supplies the scoped project binding. A test-only adapter connects to an ephemeral loopback HTTP service for staging, image creation, carousel creation, publication and readback. The test uses deterministic generated JPEGs and manually edited copy. It does not use Instagram Login, real Meta endpoints, a fixture language model or public staging.

The separate approval records the package generation, account, staging origin, revision, ordered derivative hashes, caption and alt text. Unsupported disclosures block approval. The worker checkpoints each accepted child and parent. The final attempt is persisted before the publish request. After an uncertain response, only readback can complete that job. A later edit cannot authorize new writes or erase the original evidence. Readback must match the account, submitted child handles in displayed order, caption and available descriptions. An adapter must map remote media to reviewed children independently and report unavailable alt evidence explicitly.

Before the first upload or resuming a partial upload, QT now matches the pending job to the reviewed account name, caption, three alt descriptions and ordered image hashes. New approvals require an exact HTTPS origin with no credentials, query, path or fragment. Tests also allow a loopback HTTP endpoint. An old attempted job still permits reconciliation without a new publish call. Changing the pending record failed before any further remote writes in both fresh and partial tests. The two saved desktop reviews also passed separate loopback replays with unchanged local bytes.

### Temporary photo handling

The [host transport](../crates/qt-extensions/src/workbench/instagram/publication/staging.rs) accepts a canonical HTTPS origin and a separate staging bearer credential. It sends the prepared JPEG as `POST /stage/{index}/{key}/900` with zero-based position and a lowercase 64-digit hexadecimal key. The service returns JSON with `url` on the same origin and `expires_at` in Unix seconds. `POST /retire/{key}` takes an empty body and requires `{"retired":true}`, including on repeat requests. Services must restrict access by tenant and key, enforce actual expiry and support idempotent cleanup. The client cannot establish those server properties from a response alone.

The client rejects redirects, disables inherited proxies and limits requests to 30 seconds, images to 16 MiB and response bodies to 16 KiB. Literal HTTP loopback is limited to tests and the explicitly enabled debug fixture below. The isolated tests use this same client for both operations. The staging token is absent from the account and publication calls. The mock rejected a wrong credential and refused retirement without a positive acknowledgement. Signed URLs, keys and service errors stayed out of user-facing transport errors.

The host requests a 900-second lifetime for each prepared JPEG. It checks the returned origin and remaining lifetime before submitting the image for processing. The signed URL stays in memory. The local record contains the pending deadline and the information needed to derive a cleanup key for this project, campaign, account, release, image position and digest. The staging service must enforce expiry independently, including when QT stops.

Each child keeps its temporary resource during processing. After all three report ready, QT retires the resources before creating a parent. A failed handoff attempts immediate cleanup. If removal fails, retry uses the same key. An earlier draft can remove its own temporary resources under the current matching grant and origin, without authorizing any more publication work. A lost publish response still follows readback only.

The HTTP fixture exercised invalid expiration, an unexpected origin, rejected handoff, interrupted cleanup, account loss after staging and a superseded review. A restart after failed cleanup finished with three total uploads and one publication in the fixture. Both saved desktop reviews passed separately. The fixture checks the contract and retry behavior. It cannot establish real server expiration or Meta reachability.

[Meta’s login contract](https://developers.facebook.com/documentation/instagram-platform/instagram-api-with-instagram-login/business-login) requires an exact registered return URI. Keep the app secret and long-lived token exchange on a trusted server. Request only `instagram_business_basic` and `instagram_business_content_publish` for this flow. Recheck the professional account identity before publication. The [container status API](https://developers.facebook.com/documentation/instagram-platform/instagram-graph-api/reference/ig-container) reports a container ID and processing status. A published status alone does not establish the published media ID or its ordered children. If publication is ambiguous, retain the pending reconciliation without another publish call.

Remaining work includes an authorized Instagram Login adapter, a controlled staging service, live desktop authorization and progress updates, and real-account verification. The local mock's child IDs and URLs are fixture conventions. The desktop remains local-only.

### Restart during publication

In the normal desktop, **Publication details** shows the reviewed order, descriptions, account, caption and disclosure. **Publication history** keeps a recorded job accessible after changes to the draft. A saved receipt is available offline. Live posting still needs an authorized host service.

The [Linux desktop check](../sdk/check-instagram-upload.py) runs a separate service on an ephemeral IPv4 loopback port and uses a disposable project. Supply the three synthetic fixture JPEGs named `a.jpg`, `b.jpg` and `c.jpg`. The service and connection control require both the debug feature and explicit fixture mode. The harness sets the environment for its child processes.

```sh
cargo build --locked -p qt-app --features publisher-loopback
env -u DISPLAY -u WAYLAND_DISPLAY python3 sdk/check-instagram-upload.py   target/debug/qt target/carousel-loopback target/debug/qt-cli target/twine/cards88
```

Linux debug build `3b911c13162e` reviewed the three images, connected to the test account, approved publication separately and sent it. The fixture accepted the post and dropped the response. The author went back to the carousel and reopened publication details. After stopping and reopening QT, [Reconnect test account](workspace-examples/instagram-reconnect.png) restored the original connection. **Reconcile publication** retrieved [post88](workspace-examples/instagram-reconciled.png). A second restart retained the byte-identical job, caption, ordered child handles and three descriptions. The independent service counted three uploads, three retirements, three children, one parent and one publication. No real account or public image host was used.

The host compares a digest of the displayed job and current campaign under the publication writer lock. A replacement approval from another manager invalidates the old action before service calls. **Clean up temporary photos** can only retire resources for that displayed job. It retains images needed by a current child when a later handoff is interrupted. Superseded jobs can clean up or reconcile without continuing publication. These boundary cases are covered by worker tests. The saved Activity check below uses a separate fixture.

### Saved campaign activity

**Cleanup pending** means an interrupted transfer has a cleanup record without a matching child, removal has begun after processing the three images, or a superseded draft still has an outstanding temporary image. QT saves the cleanup intent before removing the first image and clears it only after all removals succeed. On restart QT retries outstanding removals before creating the parent. The label reflects the saved job. It cannot tell whether the server has already expired the image. On Linux 0b4136ff the queue displayed this state before opening the panel and after restart. Repeat the activity check with `--cleanup`. No temporary URL is needed to render it.

Run `sdk/check-instagram-activity.py QT OUT CLI --retirement` with test binaries on Linux to reproduce the [saved cleanup status](workspace-examples/instagram-retirement.png). The disposable record retains three child IDs and one remaining expiration. The fixture checks the Activity queue before opening the panel and after restarting QT. The loopback test also confirms the job can resume without uploading those images again.

Open **Activity → All projects** to [inspect recorded jobs](workspace-examples/instagram-saved-activity.png) before opening Instagram. Each line identifies the campaign, destination, last saved phase and review prefix. A receipt includes the post ID only after consistent readback. An earlier review can still have a receipt after the author edits the carousel. The label **earlier review** distinguishes it from the current draft. Refresh Campaigns to reread local records. This view never polls Meta, reads media, retries an upload or authorizes publication. Malformed records cannot retain a previous success after refresh.
