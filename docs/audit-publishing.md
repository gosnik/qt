# E6 YouTube and Instagram implementation audit

Initial evidence used source inspection, existing `target/p5-rc/rc-test.log`, and
`/tmp/qt-instagram-replay-e16.log` only. Later desktop checks are recorded below. IDs refer to `implementation-register.jsonl`. A passing test establishes
its named local cases, not live service behavior. The replay log separately
shows `instagram::publication::tests::replay_reviewed_desktop_export` passing;
it is ignored in the workspace run without its desktop inputs.

Paths below are relative to `crates/qt-extensions/src/workbench/` unless noted.
Y = `publisher/`, I = `instagram/`; root modules are `publisher.rs` and
`instagram.rs`. Desktop panels live in
`crates/qt-app/src/desktop/project/{publisher,instagram}.rs` and corresponding
subdirectories. Package entry points are `examples/workbenches/{publisher,instagram}/`.
Test names below refer to the workspace log unless explicitly called a replay
or a documented desktop/SDK check. Plans contain the detailed procedures.

## YouTube

| Register ID / item | Owner and local evidence | Remaining gate or limitation |
|---|---|---|
| df50609d5c75 Y1 | Y `release.rs`, `publisher.rs`, `media.rs`; `release_review_is_bound_to_project_cut_and_metadata` passed. | Local review does not authorize upload. |
| 1bfeeccbb3e5 Y1.1 | `Transcript::parse`, chapters; `transcript_revision_and_chapters_bind_the_exact_cut`, `invalid_cues_and_chapter_boundaries_are_rejected`, `vtt_captions_can_overlap_but_cannot_start_out_of_order` passed. | Plain SRT/VTT subset; markup/settings are not silently supported. |
| d0110f265b5a Y1.2 | Y `release.rs::{prepare,preview,save}`, `media.rs`; release binding and unsafe-path tests passed. `optional_real_media_probe_and_preview` passed in workspace log. | Desktop restart/revocation evidence is described in the plan; the unit log alone does not establish all UI interactions. |
| e27faa3f7f68 Y2 | Y `upload.rs`, `upload/{http,oauth}.rs`; OAuth callback validation and `restart_and_reconcile_one_private_video` passed. | Actual Google consent, channel and private video verification remain open. |
| f75950385475 Y2.1 | `upload/tests.rs::restart_and_reconcile_one_private_video` and `lost_initiation_reply_cannot_be_withdrawn_or_restarted` passed. Loopback covers resume, ambiguity and mismatched owner/privacy; `upload.rs` owns durable approval/job. | Live Y2a and real OAuth exchange remain unverified. |
| 7c61dd64b09b Y2.1a | `upload_progress`, desktop Publisher Activity integration. Plan records synthetic receipt, reload and disabled startup checks. | Workspace test log does not independently prove startup UI; no remote request implied. |
| e9f90f92179d Y2.1b | `withdraw_private`, `approve_private`, `upload/tests.rs`; restart/reconciliation and lost-initiation tests passed. Plan records stale window/withdrawal checks. | A started or ambiguous job cannot be withdrawn; desktop specifics are documented separately. |
| 711fc48f3d41 Y2.1c | `upload/tests.rs::lost_caption_receipt_requires_one_exact_serving_track` passed; `upload/http.rs` reads caption content. | Real YouTube conversion and serving behavior unverified. |
| 31b1ad4659c7 Y2.1d | `upload.rs::locate_private`, `matches_relocated`; `restart_and_reconcile_one_private_video` exercises relocation in loopback. Plan records isolated desktop location recovery. | No live upload; relink does not transfer. |
| 08716faae885 Y2a | Loopback upload and caption tests above passed. Original clip fixture in `sdk/fixtures/publisher/`. | **Open** until designated authorized test channel, actual private video, assets and reopened receipt verified. |
| 2289f82e33e8 Y3 | Y `queue.rs`, `templates.rs`, `authoring/series/track.rs`; upload test's `queue_check` and authoring test helpers exercise local packaging. | Owner237–238 [local packaging](youtube-publisher-plan.md#independent-packaging) verified thumbnail selection and restart, independent French track review, alternate same-cut packaging and unchanged original receipts. Live publication remains under Y2a/Y4. |
| a0428ce8a51b Y3.1 | `queue.rs`, `release.rs`; `upload/tests.rs::restart_and_reconcile_one_private_video` calls queue checks; local isolated episode identity. | Desktop switching and restart are separate from loopback unit evidence. |
| 29487b9728be Y3.2 | `templates.rs::{save_template,apply_template}`; authoring and upload tests exercise local release boundaries. | No independent live channel verification; templates confer no upload approval. |
| bddec828a2e6 Y4 | Private upload in `upload.rs` is the current boundary. | Public/scheduled approval, remote reconciliation and Studio handoff remain open. |
| 6ee4e44f5ab8 Y5 | No qualified analytics workflow in this audit. | Separate read-only authorization, retention evidence and approved lessons remain open. |
| 277fdc068ec6 YA1 | `authoring.rs` and desktop `publisher/authoring.rs`; `editorial_cut_review_tracks_reordered_beats_and_source_changes` passed. | Local authoring only; no upload authority. |
| cc2c5329d7b8 YA1.1 | `Script`, `Review`, `handoff` in `authoring.rs`; same editorial test passed. | Unit result covers revision/reorder cases; desktop acceptance is separate. |
| 88bebfb1dbe6 YA2 | `authoring.rs::{approve_cut,add_note,revise_cut}`, `authoring/alignment.rs`; editorial and alignment tests passed. | Visual findings remain author decisions. |
| eff57ac47065 YA2.1 | `alignment.rs::comparison_preserves_ties_and_missing_evidence` passed; `apply_alignment` rechecks revisions. | No automatic approval or beat reorder. |
| cdf6893bab06 YA2.2 | `authoring/tests.rs::split_caption_alignment_keeps_the_whole_reviewed_range` and `distinct_cue_indices_can_overlap_in_time` passed. | Desktop split-caption workflow is separate evidence. |
| 983621c430b3 YA2a | Editorial cut test passed; plan records same-episode desktop exercise of Field Notes / Design. | Local authoring gate only, independent of OAuth and Y2a. |
| f1e3182da266 YA3 | `authoring.rs::{export_sheet,add_note,revise_cut}`, `authoring/blender.rs`; editorial test includes interchange helpers. | Real Blender round trip is a separate SDK/desktop gate, not established by workspace test. |
| 01428033df94 YA3.1 | `authoring.rs::export_sheet`; `editorial_cut_review_tracks_reordered_beats_and_source_changes` exercises production sheet. | Check `sdk/check-publisher-blender.sh` for external interchange evidence. |
| 56d1caa9a198 YA3.2 | `authoring.rs::{add_note,revise_cut}`; editorial test exercises note and revision isolation. | Private notes remain local; no release approval implied. |
| e7e5371accfb YA3.3 | `authoring/blender.rs`, `sdk/publisher-blender.py` and `sdk/check-publisher-blender.sh`. | External Blender execution requires its own gate; not run by workspace suite. |
| 7acd6cc86cb4 YA4 | `authoring/series.rs`, `series/{track,clip,derivative}.rs`; editorial test calls series helpers. | Authorized audience/analytics learning remains Y5. |
| 0e152f2c3a2c YA4.1 | `series.rs::{save_idea,decide_idea,reuse_idea}`; editorial test exercises library reuse. | Local editorial approval only; source revisions checked on reuse. |
| 913ab2b805af YA4.2 | `series/{track,clip,derivative}.rs`; editorial test calls track, clip and derivative helpers. | Independent local deliverables, no distribution authority. |
| ec2b036a5765 YA4.2a | `series/track.rs::{save_track,export_track}`; editorial test calls `exercise_tracks`. | Local SRT export only. |
| e1e1c9852def YA4.2b | `series/clip.rs::{render_clip,preview_clip,approve_clip,export_clip}`; editorial test calls `exercise_clips`. | Local media tools required; no upload. |
| c96fb75d6a28 YA4.2c | `series/derivative.rs::{open_derivative,save_derivative}`; editorial test calls `exercise_derivative`. | Independent review does not authorize upload; analytics remains open. |

## Instagram

| Register ID / item | Owner and local evidence | Remaining gate or limitation |
|---|---|---|
| 63097f3a26fb IA1 | `instagram.rs::{prepare,save,export}`; `local_release_binds_order_crop_copy_and_exact_assets`, `reviewed_package_release_survives_restart_and_refuses_stale_or_changed_assets` passed. | Synthetic images are offline fixtures; real cleared media/account needed for live gate. |
| e62af7a6f837 IA1.1 | `instagram/tests.rs` local release and restart tests plus `guarded_sources_reject_escape_hidden_and_symlinks` passed. | Exact local export only; no publication permission. |
| b0c6115c14a8 IA1.2 | `qt-app/src/desktop/project/instagram.rs` preview/navigation; saved release test passed. | Gesture, focus, narrow layout and restart interaction require desktop evidence. |
| 4a9e9639fb40 IA1.3 | `qt-app/src/desktop/project/instagram/assistance.rs` and `opt_in_request_and_reply_are_bound_to_original_card_numbers` passed. | Fixture payload validation does not establish a live model request. |
| 378dd1635575 IA2 | `instagram/publication.rs` typed service, approval and durable state; `reviewed_carousel_reconciles_one_post_after_lost_reply` passed. | Authorized Instagram Login, real staging and Meta publication not verified. |
| b25b4ef41aba IA2.1 | `instagram/publication/{mock,tests}.rs`; lost-reply reconciliation test passed. | Loopback only, including simulated service failures. |
| 8266767d98b6 IA2.2 | `publication/tests.rs::replay_reviewed_desktop_export` ignored in workspace run; separate `qt-instagram-replay-e16.log` reports 1 passed using supplied desktop project/review. | Loopback replay only, no live endpoint. |
| f02928ad1e21 IA2a | Local reconciliation and desktop replay above passed. | **Open** until designated eligible professional test account confirms post ID, permalink, order, caption and available alt-text evidence after restart. |
| f3a7a4eb617c IA3 | [Local campaigns](instagram-author-plan.md#campaigns-and-guides) have separate drafts and receipts. Private account guides and reviewed transcript reuse run under live project grants. | [Reel production notes](instagram-author-plan.md#a-reel-shot-list-from-a-reviewed-episode) and [portrait Story export](instagram-author-plan.md#export-a-portrait-story) passed locally. [Story drafts](instagram-author-plan.md#reopen-a-private-story-draft) are private per card and require a new preview after reopening. [Finished Reel playback and export](instagram-author-plan.md#review-a-finished-reel) passed with silent and [narrated MP4s](instagram-author-plan.md#reel-audio-check). Physical devices, account eligibility and live handoff remain open. |
| 396808e18608 IA4 | Existing `publication.rs` revision-bound approval and reconciliation are reusable. | Calendar, delayed staging, scheduling and missed-run verification remain open. |
| af97c0b38f34 IA5 | Existing publication receipt supplies identity context. | Separate read-only insights authorization, account/post matching and approved lessons remain open. |

## Local media rerun

Owner87 generated a fresh 36-second Field Notes clip with
`sdk/fixtures/publisher/build.sh`. The owner86 workspace test binary ran all
14 Publisher tests with the absolute fixture directory in `QT_PUBLISHER_FIXTURE`.
This matters because the media-dependent tests return early without that
variable. The probe, preview, multi-cue alignment, timing, production sheets,
clips, tracks, independent derivative reviews, queue and private transfer
recovery checks passed. The transfer used a loopback service. No account was
connected. The ignored Instagram export replay needs its own matching export.

Owner86 separately ran `sdk/check-publisher-blender.sh` in Blender 5.3.1 on
the Field Notes v4 sheet. The reopened markers and frame 313 feedback matched
and the changed marker prevented export. See the YA3.3 entry in PLAN for the
earlier desktop import of the v3 note.

## Temporary Instagram staging

The [host lifecycle](instagram-author-plan.md#temporary-photo-handling) passed 13 Instagram tests on Linux. Both opted-in synthetic desktop replays passed individually. All original fixture checksums matched. The loopback fixture provides synthetic expiration times and records retire calls. No real account or staging service was used.

## Desktop review replay

Owner91 ran the ignored `replay_reviewed_desktop_export` twice, once per matching
`QT_INSTAGRAM_TEST_REVIEW` under the IA1.3 profile, with
`QT_INSTAGRAM_TEST_PROJECT` set to the absolute path of `target/twine/cards88`.
Both release manifests (`94565191…` and `c45eb105…`) passed asset, caption,
alt text and ordering checks. Each mock lost the publication reply and recovered
one receipt across restart. The review files, JPEGs and exports matched the
pre-run SHA-256 inventory. The [desktop evidence](instagram-author-plan.md#browse-the-prepared-sequence)
covers narrow layout, keyboard and swipe interaction separately. These results
qualify the local workflow only. IA2a still needs an eligible designated account
and cleared media.


## Field Notes source and shot checks

The later owner146 checks used the local fixture and isolated X11. The script panel loaded a previous-format plan, saved a required shot, followed the missing-shot link from Grid to Type, marked the shot captured and opened the matching transcript. A changed source and an unsaved buffer each stopped a replacement. The cut panel independently opened that evidence beside the missing-shot finding. The workspace suite included the selected-source lease test and the 36-second editorial workflow. No credentials, uploads or model calls were part of these checks.

Subsequent Linux checks covered [shot asset ranges](youtube-authoring-plan.md#attach-footage-to-a-shot), [script import](youtube-authoring-plan.md#import-an-episode-script), [reviewed suggestions](youtube-authoring-plan.md#suggest-beats-and-shots), [coverage](youtube-authoring-plan.md#check-coverage), [claim evidence](youtube-authoring-plan.md#check-a-claim) and [optional scoped review](youtube-authoring-plan.md#ask-for-a-second-reading). The YA1 and YA2 checks concern local authoring. The private upload and channel analytics still require their own authorized checks.

## Isolated desktop publication checks

The [Publisher check](youtube-publisher-plan.md) recovered an interrupted private video on loopback. Its second run retried the thumbnail and reconciled a lost caption response against the same video. The fixture observed one video, one thumbnail and one caption insertion. The returned caption timing and saved receipt survived verification.

The [Instagram check](instagram-author-plan.md#restart-during-publication) kept one local HTTP service alive across two desktop restarts. It recovered one carousel after the missing publish response. The service counted one post. The tests cover the desktop and local host contracts. They do not qualify Google consent, Instagram Login, a deployed staging host or a real account.
