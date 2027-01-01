# Historical novel acceptance audit

Scope covers the Novel workspace, eight historical phases and Acceptance audit sections of [the register](implementation-register.jsonl). IDs are immutable. The mapping below identifies implementation owners and relevant checks, with gaps separating source/test evidence from observed desktop behavior. Paths are relative to `crates/` unless stated otherwise.

## Evidence boundaries

The workspace run in `target/p5-rc/rc-test.log` passed. The explicit ignored runs in `target/p5-rc/ignored/` passed for qt-novel, conditional, publication_boundary and Harlowe; see the named logs for their filtered counts. `target/p5-final/ollama.log` failed the live route review and `ollama-retest.log` passed it. These runs do not establish all UI workflows or model quality. See [P2 baseline](desktop-parity-restoration.md) for the disposable existing-draft observations and missing controls, and [Novelist audit](audit-novelist.md) for later implementation mappings. P2 baseline failures need desktop retests before closing the corresponding acceptance clauses.

## Owners, checks and gaps

**H1 · Workspace and writing**
- Owners: qt-novel/src/book.rs, book/project.rs, index.rs, workshop.rs, publish.rs; qt-app/src/manuscript/, files/navigator.rs, layouts.rs.
- Checks: qt-novel/tests/{project_files,variants,style_exports,review}.rs; P2a/b/e.
- P2a/b/e later verified alternate opening, exact line comparison, rewrite decisions, typewriter scrolling and daily count changes on disposable drafts. The cb Markdown export check covered formatted text. Other formats have separate gates.

**H2 · Structured bible**
- Owners: qt-novel/src/story/{bible,entities,continuity,symbols}.rs, book/project_history.rs, package/bible.rs; qt-app/src/manuscript/bible/.
- Checks: qt-novel/tests/bible.rs, variants.rs, story_ledger.rs; P2d.
- Limits: source and persistence checks cover domain behavior. Owner79 subsequently checked notebook restoration and separate alternate edits, same-size version drift, two-way profile navigation, edits and stale approval refusal on a Legacy Coast copy. See [Novelist foundations](audit-novelist-foundations.md).

**H3 · Branching**
- Owners: qt-novel/src/structure.rs, structure/{paths,rules}.rs, twine.rs, package/twee.rs; qt-app/src/manuscript/{branches.rs,sugarcube.rs}.
- Checks: qt-novel/tests/{conditional,twine_native,twine_reimport,sugarcube_state,twine_harlowe}.rs; P2d/e.
- P2d verified chapter editing and the current-route export on a Legacy Coast copy. Twine has separate pinned-runtime checks in P2e.

**H4 · Reader preview**
- Owners: qt-novel/src/reader/{routes,playtest,coverage}.rs; qt-app/src/manuscript/preview/.
- Checks: qt-novel/tests/{playtests,route_context}.rs.
- Limits: named route resume and Back need interactive verification on the same saved route after restart.

**H5 · Route continuity**
- Owners: qt-novel/src/reader/{facts,contracts,routes}.rs, story_context/; qt-app/src/files/context/.
- Checks: qt-novel/tests/{route_context,conditional_canon,contracts}.rs; Ollama retest above.
- Limits: one live isolated model run supports scoped request behavior; it does not qualify arbitrary model answers or every route.

**H6 · Portable publication**
- Owners: qt-novel/src/package/{formats,bible,feedback,reader.html}, publish.rs; qt-app/src/manuscript/{publishing.rs,editions.rs}.
- Checks: qt-novel/tests/{publication_boundary,feedback,style_exports}.rs; P2c.
- P2c later exercised the reader-to-author comment round trip, source navigation, duplicate rejection, address and reopen on a disposable Legacy Coast project.

**H7 · Conditional storytelling**
- Owners: qt-novel/src/story/condition.rs, reader/{contracts,coverage,routes}.rs, structure/rules.rs.
- Checks: qt-novel/tests/{conditional,conditional_canon,playtests}.rs; conditional ignored log.
- Limits: bounded route exploration and finite test fixtures do not establish all possible loops or arbitrary native Twine runtime behavior.

**H8 · Revisions and feedback**
- Owners: qt-novel/src/package/{compare,feedback}.rs, book/project_history.rs; qt-app/src/manuscript/{editions.rs,preview/compare.rs}.
- Checks: qt-novel/tests/{feedback,variants,corrections}.rs; P2a/c.
- P2a/c superseded the baseline gaps with a saved line comparison, alternate editing and return to original, quoted feedback export, reopen and restart. Check stale anchors separately.

**H9 · Narrative assistants**
- Owners: qt-novel/src/story_context/{route,editorial}.rs, story_ledger.rs; qt-app/src/manuscript/preview/{model_reader,playtest,threads}.rs and files/context/.
- Checks: qt-novel/tests/{review,story_context,route_context,corrections}.rs; Ollama logs above.
- Gemma live review passed on retry after the parser refused an inaccurate citation. P2b covered accept/reject/undo. The cb margin probe also verified two acceptances, two undos and stale refusal against a loopback provider.

## Register mapping

Every historical ID below maps to the owner/check/gap key above. Broad workspace requirements span multiple keys where appropriate.

| Register ID | Key |
|---|---|
| `7c5bc59bdb56` | H1 |
| `af743afd6462` | H1 |
| `c658c064f317` | H1 |
| `dd8cbdfe5a09` | H1 |
| `73fa27c2ca47` | H9 |
| `3f32aa1ab9ea` | H2 |
| `735839e235c5` | H5 |
| `23505ce247d0` | H1 |
| `0d7418e2137d` | H6 |
| `e67f6e585ff0` | H2 |
| `2950fdd0d99b` | H2 |
| `4de3b776a8a9` | H2 |
| `05f645e85423` | H3 |
| `6b4f2edc7961` | H3 |
| `f47382432274` | H3 |
| `f402ab55fd71` | H3 |
| `0880d872fb82` | H4 |
| `3e9172602116` | H4 |
| `e5780a95807e` | H5 |
| `fb58df5054f6` | H5 |
| `3ac6b303cc17` | H5 |
| `270c8e04a359` | H5 |
| `8bbaa40dc76b` | H6 |
| `b3799858ef83` | H6 |
| `4f54389beb7b` | H6 |
| `cd40188fcd62` | H7 |
| `d350a996d269` | H7 |
| `4ce2a2efee07` | H7 |
| `2f00fec65c83` | H8 |
| `caef5d60799c` | H8 |
| `c3ef3ba20b76` | H8 |
| `1ed9d6a9b3fa` | H9 |
| `b0a09ee31e70` | H9 |
| `ffddffe7f746` | H9 |
| `692bf59f6adf` | H9 |
| `197fcc8e7bcb` | H9 |
| `e1d8f5f462e0` | H1–H9 |

## Current review addendum

The following covers historical Novelist rows still marked Awaiting review in the register, as of the owner89 snapshot. It is a source-and-recorded-evidence assessment, not a new desktop or live-model run. Current Linux desktop gates are identified separately from historical GPUI evidence. Domain tests cited below are recorded passing in `target/p5-rc/owner89-test.log`; the live route model test there was ignored. The earlier full-model narrative in PLAN is historical and must not be treated as a fresh run on owner89. Foundation rows `af743afd6462`, `c658c064f317`, `dd8cbdfe5a09`, `73fa27c2ca47`, `3f32aa1ab9ea`, `735839e235c5` and `23505ce247d0` are assessed individually in [Novelist foundations](audit-novelist-foundations.md).

| ID | Current evidence and remaining gap |
| --- | --- |
| `f402ab55fd71` | `qt-novel/src/twine.rs`, `package/twee.rs` and `tests/twine_native.rs` own inert source and HTML import. Harlowe/SugarCube gates are separately recorded in PLAN; verify both requested legacy input formats, warnings and untouched source in the current desktop for this broad row. |
| `0880d872fb82` | `reader::tests::graph_preview_preserves_loops_and_reports_missing_targets_and_dead_ends` and `linear_books_start_at_first_scene_and_continue_in_manifest_order` passed. A current desktop read-only loop/Back/Restart gate remains to be matched to all criteria. |
| `3e9172602116` | `reader::routes::tests::saved_branching_route_restores_loop_and_rejoining_choice_history` and `saved_route_is_rejected_when_a_past_choice_loses_its_required_discovery` passed. H4 records that named route resume and Back after restart still need interactive verification. |
| `e5780a95807e` | `story::tests::bible_knowledge_uses_character_ids_and_does_not_leak_future_evidence` and route history tests passed. Current UI split/merge/loop/Back and name/ID inspection together need a desktop gate. |
| `fb58df5054f6` | `story::tests::beliefs_and_secrets_use_the_fact_knowledge_shape` and `a_fact_about_a_character_is_not_their_knowledge` passed. Source and isolated route tests do not by themselves establish the full authoring and viewpoint UI journey. |
| `3ac6b303cc17` | `reader/routes.rs` and route comparison tests own bounded path analysis. Inspect always/sometimes/never and selected evidence on the current desktop; a partial bounded search is not proof of an exhaustive result. |
| `270c8e04a359` | `reader/routes.rs` and `manuscript/preview` construct scoped isolated requests. H5 records a local model retry, not qualification of all viewpoints or arbitrary replies; a fresh wire and UI isolation gate remains. |
| `8bbaa40dc76b` | `package::tests::branching_export_round_trips_only_reader_fields` passed. Current desktop schema-1 JSON and Markdown round trip, stable IDs and metadata exclusion together remain to be demonstrated. |
| `b3799858ef83` | `package/bible.rs` and bible domain tests cover author export/reload. Verify current desktop export and stable IDs after edit/reorder rather than relying on the historical acceptance narrative. |
| `4f54389beb7b` | `package::formats::tests::html_keeps_conditional_prose_and_navigation_in_the_reader_projection` and `conditional_editions_preserve_choices_but_never_include_author_metadata` passed. A current desktop offline reader and repeated route export gate with exclusion checks remains. |
| `cd40188fcd62` | `reader::routes::tests::route_pages_hide_locked_choices_and_backtracking_forgets_discarded_discoveries` and stale saved-route test passed. Verify preview and published HTML agree through the same loop in current desktop/browser. |
| `d350a996d269` | `structure/rules.rs`, `reader/routes.rs`, `package/formats.rs` implement stateful choices. Domain tests support guarded paths; the complete preview/saved-route/comparison/offline Back and Restart matrix needs current interactive evidence. |
| `4ce2a2efee07` | `structure/rules.rs` and conditional tests implement bounded diagnostics. Witness and bound behavior are test-backed, but the full current desktop diagnostic presentation is not independently qualified here. |
| `2f00fec65c83` | `package/compare.rs` and edition tests own stable-ID comparison; P2a records a current desktop saved line comparison. The complete two-edition rename/add/delete/route and unrelated-input UI matrix remains. |
| `caef5d60799c` | `package/compare.rs` and reader package tests cover revision identity and legacy formats. Match the current exported editions and reordered stable IDs to a desktop gate. |
| `c3ef3ba20b76` | `package::feedback::tests::moved_unicode_anchor_resolves_but_duplicate_or_removed_anchor_does_not` passed; P2c records current reader-to-author import, address and reopen. Verify all conflicting IDs and changed/missing-target states in the same current UI gate. |
| `1ed9d6a9b3fa` | `reader/routes/review.rs` and preview model-review UI provide isolated cited review. Historical model retest is recorded under H9; owner89 ignored the live model test, so a fresh selected-viewpoint gate remains. |
| `b0a09ee31e70` | `reader/routes/review/` supports the review scopes; H9 reports one successful live review after citation rejection. This is not a fresh six-mode, two-viewpoint isolation matrix; keep that model gate open. |
| `ffddffe7f746` | `reader/routes/review/approval.rs` and revision tests bind evidence; route tests distinguish repeated visits and stale paths. Current desktop preview/send and malformed/off-route refusal matrix still needs direct evidence. |
| `692bf59f6adf` | `reader/routes/review/approval.rs`, proposal queues and `files/context.rs` implement review actions; P2b and margin probe cover passage accept/reject/undo, not every fact/relationship proposal action. Verify separate approval and dismissal in current UI. |
| `197fcc8e7bcb` | `qt-core` provider/isolated-completion tests and H9 record the historical reasoning-off wire check. Owner89 did not run a live model; rerun the exact current wire gate before treating the historical assertion as current qualification. |
| `e1d8f5f462e0` | This umbrella depends on all eight phases and the six-review/two-viewpoint live gate. Owner89 domain tests and current desktop slices do not establish that complete cross-phase run. Keep open until the full specified gate passes. |

No missing host control is asserted from a test-evidence gap alone. In particular, the still-open live and desktop gates above are qualification requirements, not proof that the corresponding implementation is absent. The implemented endpoint editing fix and current desktop check are recorded separately in PLAN; do not regress it when reconciling these rows.

### Phase 5 and 7 local recheck

On the current working tree, `source target/e16/cargoenv; cargo test -p qt-novel --test bible --test feedback --test conditional --test publication_boundary` passed 17 tests, with the two browser tests ignored in that invocation (`target/p5-rc/owner95-editions-integration.log`). `cargo test -p qt-novel --test bible --test feedback --test conditional --test publication_boundary --lib package::` ran 15 package library tests; its integration targets were filtered out (`target/p5-rc/owner95-editions.log`). Separately, the actual Chromium replay ran both ignored browser tests and all nine conditional/publication-boundary tests passed (`target/p5-rc/owner95-offline-reader.log`). It compares QT-generated offline HTML with the domain Reader through both ferry endings, choice availability, Back and Restart; this is not a fresh Bevy desktop replay or an OS-enforced network isolation check.

| ID | Recheck and desktop boundary |
| --- | --- |
| `8bbaa40dc76b` | `package::tests::branching_export_round_trips_only_reader_fields` and malformed-target tests passed. Current `manuscript/editions.rs` exposes Export and Read edition; P2c records a current desktop export and reader/feedback journey. A single current desktop JSON-plus-Markdown reimport and metadata-exclusion matrix remains to be matched to the full requirement. |
| `b3799858ef83` | `package::bible::tests::export_migrates_legacy_records_and_round_trips_author_data`, stable-ID and unknown-scene checks passed. `manuscript/publishing.rs::bible_ui` exposes author bible export; this view has no author-bible reload control. Validated reload is currently evidenced by domain API tests, not a desktop reload workflow. |
| `4f54389beb7b` | The Chromium ferry and Harbor comparisons passed, including both ferry endings and private-data checks. `publishing.rs::reader_ui` and `route_ui` expose offline HTML and selected route Markdown; owner91 preview gate covers loop and stale route. A current desktop export-to-browser run for this exact combined contract remains distinct from the domain/browser gate. |
| `2f00fec65c83` | `package::compare::tests::reports_distinct_changes` and `accepts_legacy_json_and_rejects_other_stories` passed; `editions.rs` exposes Compare editions. P2a's version comparison is manuscript history, not the full two-reader-edition rename/add/delete/route matrix. |
| `caef5d60799c` | `package::tests::revision_id_is_deterministic_and_includes_markdown`, `loading_recomputes_revision_after_package_edits`, and prose-only comparison passed. Legacy package comparison is test-backed; current Bevy edition UI exposes loading and comparing, but this audit did not rerun the full legacy/reorder desktop scenario. |
| `c3ef3ba20b76` | All four feedback integration tests passed, including duplicate, tampering and stale decisions. P2c records reader comment export, author import/source navigation, address/reopen/restart and duplicate/mismatched edition rejection. `editions.rs` exposes those controls; use P2c evidence for its exercised path, not as proof of every missing/changed-anchor permutation. |

### Current Linux follow-up to the historical gaps

- Owners 91 and 95 exercised named route resume after process restart, distinct choices reaching the same destination, stale refusal, linear preview, missing targets and dead ends. See the Phase 3 notes in PLAN.
- Owner95 ran the live local Gemma 4 12B review gate on the temporary Last Ferry project. Eight review modes, the second ending, two viewpoint continuity reviews and two questions passed. This establishes a specific successful run. It cannot guarantee future model interpretations.
- Owner97 exercised independent dismissal, passage replacement, stale refusal and two separately queued notebook proposals. A domain test restored the pre-replacement draft. The edition comparison displayed all change categories on edited scratch packages and refused an unrelated story.
- Owner98 verified author bible reload, schema, story ID and scene references without merging private records. Owner99 checked the all-path and selected-route reports at a merge before inspecting the isolated reader request for spoilers.
