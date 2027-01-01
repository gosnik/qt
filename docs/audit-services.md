# Service, memory, IDE and platform audit

Scope is the implementation register entries below. Test names describe checked-in coverage, and the P5 log records a workspace run. These do not establish unobserved GUI, remote-host or cross-platform behavior. Keep those acceptance portions open.

## Governed memory

| Register ID | Owner and exercised coverage | Remaining evidence |
|---|---|---|
| 9a7091838698 | qt-memory views/review; tests/views.rs review_inbox_edit_and_approve_flow and review_inbox_landing_names_the_newest_dream_review | Desktop inbox visual order and keyboard flow still need direct inspection. |
| 20045574cdf2 | qt-memory retrieval/recall; tests/recall.rs unicode_recall_and_tokenless_queries_do_not_browse_the_scope, relevance_ranks_ahead_of_scope_and_weak_matches_are_cut | Covers deterministic lexical cases, not a broad relevance benchmark. |
| 9e34f5288efe | qt-memory store and model; tests/archived_schema.rs migration and archive compatibility, tests/store.rs | Linux fixture evidence; no independent platform database migration proof. |
| abc1210d4987 | qt-memory ingestion/runtime; tests/runtime.rs capture_worker_ingests_attributes_and_cleans_spool and spooled_episodes_are_recovered_after_restart, tests/store.rs | No new live provider capture claim. |
| a0ba4c0fbd17 | qt-memory retrieval, code, recall; tests/retrieval.rs and recall.rs, tests/surfaces.rs | Dense retrieval with arbitrary installed embedding models requires hardware/model qualification. |
| 873f5f54e824 | qt-memory context/prehandler; tests/runtime.rs augmentor_inserts_context_before_current_user_message | No fresh live child or desktop context inspection. |
| 8cee5f60a718 | qt-memory recall/context; tests/recall.rs relevance and tests/runtime.rs long_memories_are_excerpted_into_the_context_instead_of_dropped | Fixture relevance is narrower than an external benchmark. |
| 4551d722ca2f | qt-memory presearch/runtime; tests/runtime.rs pre_search_queries_widen_recall_and_gather_condenses_a_larger_set and rejected_prehandler_output_falls_back_deterministically | Live child quality is separate from protocol tests. |
| 817392c53bac | qt-memory review; tests/review.rs approve_preview_then_apply_with_revision_and_token, batch_jobs_apply_previewed_items_in_background, tests/views.rs | Native GUI batch and restore walkthrough not recorded here. |
| fef25a0dbe3a | qt-memory dreaming/research/verifier; /tmp/qt-qwen-dream-e2e.log and /tmp/qt-qwen-verifier-e2e.log show real local Dream and verifier children, successful receipts | The earlier Dream log used a stub. Real title search and public fetch subsequently passed. The offline 3B verifier passed the public positive control. The 7B control remains open. |
| 86e5fd32739e | qt-memory skill_import/qtmem; tests/imports.rs reads_qtmem_v3_read_only_and_imports and skill_import_creates_detects_unchanged_and_supersedes | Confirm actual external archives and operator export/prune/scrub separately. |
| a4d1b2e8493a | qt-memory tools, slash, cli, rpc; tests/surfaces.rs covers tool gating, CLI, RPC and slash | Desktop review accessibility remains separate. |
| 8a3670f25a03 | qt-memory capture_model/settings; tests/capture_model.rs configured_prompts_reach_the_children, rejected_capture_output_falls_back_or_skips | Live capture model quality and desktop prompt editing not established by fixture. |
| 0ebf4e789f3f | qt-memory manage; tests/manage.rs mutating_management_tools_wait_for_approval and rpc_management_actions | Desktop interaction needs separate evidence. |
| 24d39e183fb1 | qt-memory views, qt-app desktop; tests/views.rs dashboard_operations | Native GPUI window was replaced during desktop migration. Verify current Bevy/egui dashboard presentation and keyboard access. |
| b0c6360634af | qt-memory scope/runtime, qt-cli tests/memory_scope.rs and qt-memory tests/runtime.rs every_session_and_the_memory_cli_share_the_working_tree_scope and per_session_scopes_of_the_working_tree_are_adopted_on_open | CLI/runtime coverage does not establish desktop inbox counts after restart. |

## Headless server and local model gateway

| Register ID | Owner and exercised coverage | Remaining evidence |
|---|---|---|
| d8aeddac4a39 | qt-core local_models/config and backend, qt-server config; qt-server tests/server.rs serves_gateway_and_agent_api | Fixture worker does not prove multi-GPU/model capacity. |
| e4cc99dc549f | qt-core local_models and qt-server gateway | No Plex inventory or real model loading evidence in P5 smoke. |
| 69d0587f87fb | qt-core local_models/backend, provider/models; server fixture worker in tests/server.rs | Real model inference depends on installed weights and hardware. |
| 4867dc96111b | qt-server gateway/http; tests/server.rs serves_gateway_and_agent_api | Linux local fixture only. |
| 47abb79c4a67 | qt-server agent; tests/server.rs and target/p5-rc/linux-smoke/run.json show successful loopback agent response | No real external provider acceptance implied. |
| f996dbfd9f71 | qt-server routing; tests/server.rs | Real classifier quality and model routing under load not measured. |
| f4e05f72463e | qt-server http/config; tests/server.rs | Audit real non-loopback deployment, secret rotation and transport separately. |
| da498b585ba5 | qt-server cli and qt-cli; target/p5-rc/linux-smoke/server.log and run.json | CLI smoke is Linux only. |

## Project IDE

| Register ID | Owner and exercised coverage | Remaining evidence |
|---|---|---|
| 02784d43928d | qt-core ssh.rs, projects.rs; ssh.rs checked_exec_rechecks_authority_before_sending_command | Owner150 verified project save, reconnect, desktop switch and local recovery against an independent OpenSSH VM. |
| dd12fc9f0465 | qt-core ssh/worker.rs prepare_worker, run_worker_tool; ssh.rs concurrent_commands_share_one_authenticated_connection | Connection fixture is not a deployed remote qt worker compatibility test. |
| 38599091cacc | qt-core ssh.rs list_folders/resolve_folder; qt-app desktop/project.rs | Remote browse dialog, cancellation and permission failures need host-backed UI verification. |
| 62347f54e0ce | qt-app desktop/project.rs, files.rs, desktop.rs; existing workspace tests and P5 desktop smoke | No evidence of complete editor navigation in P5 smoke. See desktop-parity-restoration.md P3 for file/line and dirty-buffer checks. |
| c20c33cbcf53 | qt-app desktop/project.rs dock construction and layouts; P5 layouts.log | Layout smoke alone does not prove divider dragging and persisted split after restart. |
| 4bc773b697c2 | qt-app desktop/project.rs egui_dock and layout state | Direct desktop drag, hide, restore and narrow-width checks remain. |
| 4168bbf8ea4d | qt-app files.rs, qt-core index and qt-index; index tests/tools.rs | Multi-language highlighting and nested definition/reference return need live editor checks. |

## Platform

Owner135 private Linux AppImage launcher check registered twice in an isolated home, validated the desktop entry and icon bytes, and GIO mapped a window after the original process exited. The registered entry points to the durable AppImage path containing spaces. A strengthened rerun closed the original AppImage GUI child before GIO, then observed a painted window and opened the command palette by keyboard. That window started in the extracted AppImage `usr` directory as its project, which the QT-owned AppRun fixed in owner141. The repeated direct and GIO checks matched each expected working directory, title and visible UI. Native macOS and Windows checks remain open. Evidence: `target/p5-rc/owner135-launcher/report.json` and `sdk/check-appimage-launcher.py`.

Owner138 private Linux Page check kept the document count at four words before and after [multi-paragraph quotation](workspace-examples/writer-paragraph-quote.png). It also checked bullet refusal, CRLF bytes, selection, undo, redo and toggle back without novel.json. The [focused quote](workspace-examples/writer-focused-quote.png) also counted four words and copied the projected paragraph separator in owner142. Cross-platform coverage remains open. The workspace suite passed 1,528 tests with 26 ignored, with formatting and both strict Clippy checks passing.

| Register ID | Owner and exercised coverage | Remaining evidence |
|---|---|---|
| 7df71b5cfd2c | Linux Settings registration repeated and desktop entry/icons checked in owner135; GIO mapped a window. | Owner141 fixed the extracted `usr` project and verified direct and GIO working directories, paint and keyboard palette. Native macOS and Windows checks remain open. |
| c65c24844761 | .github/workflows/ci.yml Linux, macOS and Windows matrix; target/p5-rc/rc-test.log local workspace tests | Workflow definition does not establish successful hosted runs on the release revision. |
| 4791a14b62a1 | .github/workflows/release.yml, packaging/scripts/package.sh; target/p5-rc/linux-smoke CLI and server logs | Owner149 imported and installed the Linux Flatpak in an isolated user directory. CLI version and editor saved bytes passed. Owner151 passed native Windows MSI database checks, administrative extraction, four matching ZIP payload hashes and desktop and CLI loads on dell. The macOS app and interactive Windows installation remain open. |
| 8339c7b3bc95 | Desktop Bevy/egui host; Linux smoke artifacts under target/p5-rc/linux-smoke | Manual macOS and Windows GUI verification remains open, including clipboard, shortcuts and migrated layouts. |

## Evidence boundaries

The P5 workspace log is target/p5-rc/rc-test.log. Its compilation path points to a separate verification tree, so it should be associated with the candidate snapshot before release sign-off. Linux smoke output is under target/p5-rc/linux-smoke; run.json records a loopback response, and usage.json reports zero calls for that particular run. The Dream and verifier logs are local-model runs with a stubbed research child. The desktop-specific outstanding checks in docs/desktop-parity-restoration.md P3–P5 remain applicable. No external services, builds or platform runs were initiated for this audit.

## Governed memory follow-up

The local Qwen CPU capture receipt in target/p5-rc/capture-model.log records
two candidates with no fallback. The isolated capture-only desktop fixture
verified typing, saving, restoring and removing a multiline prompt in
target/p5-rc/owner12-memory-capture. The management fixture recorded two
reviewed changes, the replacement ID, tag and reasons in
target/memory-management-final/results.json. The guard tests in
target/p5-rc/memory-guard-test.log cover an intervening same-status change
on either endpoint. The capture receipt establishes the protocol and
storage path, without claiming general extraction quality.

### Integrated Linux rerun (owner16)

The workspace log target/p5-rc/owner16-test.log records 1,454 passing, 26
ignored. Six archived schema cases cover migration equality, partial upgrade,
future format refusal, an existing database, fresh schema equivalence and
permissions. The scope runs cover a linked worktree, path adoption, RPC
from two directories and the CLI. Recovery scanned beyond 10,000 receipts.
Recall covered relative BM25, weak-match filtering, graph fusion, dense
index activation and persisted code recall in a fresh process. Context tests
covered redaction, strict selection validation, excerpt budgets, insertion
before the user turn and deterministic fallback. This is a functional rerun.
It supplies no new LoCoMo or PrecisionMemBench scores.

All 14 review integration cases passed, including compare-and-set, evidence
and scope requirements, preview tokens, batch work and reopening. Store tests
exercised cross-scope restore and reference remapping. Import checks covered
read-only qtmem v3 and skill succession. Scrubbing included history and FTS.
The public research child with a loopback model reached the public service
but encountered a verification page. No evidence was accepted from that run.

### Follow-up verification

Linux owner20 passed the workspace suite (1,459 passed, 26 ignored) and the editor probe suite (126 passed, 19 ignored). The server entry-point probe exercised all three CLI and desktop paths without a display. The provider test exercised task, file-tool result and replay with redaction on and off. This did not redeploy Plex or measure classifier quality. See `target/p5-rc/owner20-{server,test,probe-test}.log`.
Linux owner17 passed project creation and switching against a disposable OpenSSH daemon, including failed credentials, browse, cancellation and reconnect. The daemon ran on loopback. Remote worker execution and a separate host were outside this check.

## Local memory selection

The [offline comparison](../sdk/check-memory-selector.py) uses seven short local notes and two sets of three independently worded questions. Each question has one labeled source. Each mode has an isolated store and agent home. After building `qt-cli` and the `qt-memory` example `amb_bridge`, run the following from the repository root.

```sh
python3 sdk/check-memory-selector.py --model models/qwen2.5-3b-instruct-q4_k_m.gguf --output-dir target/selector
```

Build 264, CPU Qwen 2.5 3B Q4_K_M, [per-case results](workspace-examples/memory/local-selector.json). Hits count questions whose selected documents contained the labeled source. Total items count every selected document. Time includes starting a child when used. Gather-only skipped selection twice for an empty pool in the second set.

| Mode | First set hits / items | Median | Second set hits / items | Median |
|---|---:|---:|---:|---:|
| Deterministic recall | 3 / 9 | 12 ms | 1 / 1 | 4 ms |
| Pre-search and gather | 3 / 3 | 12,836 ms | 2 / 2 | 10,909 ms |
| Gather only | 3 / 3 | 7,938 ms | 1 / 1 | 4 ms |

Earlier runs on the original questions included two timeouts and one incomplete selection across six model-assisted calls. Aliases alone eliminated those failures on the repeat but selected 20 items with both stages. A minimal-evidence instruction then dropped two of three answers. The final local prompt and smaller candidate representation retained all three. In the second set the weather question still yielded zero candidates even after pre-search. No selector can recover an absent candidate. These small smoke runs explain the implementation change. They cannot establish quality or latency on LoCoMo or PrecisionMemBench. The second set was introduced during iteration, so a larger independent evaluation is still needed.

### Public retrieval fixtures

Use [LoCoMo data](https://github.com/snap-research/locomo/blob/3eb6f2c585f5e1699204e3c3bdf7adc5c28cb376/data/locomo10.json) and the [PrecisionMemBench fixtures](https://github.com/tenurehq/precisionMemBench/tree/61a712a1754e7d27b6dee42da32a2c214b003ece/fixtures). Only local JSON files are read. The harness verifies their hashes before ingestion. Keep the input and private stores outside version control. A model run can take over an hour on CPU. The following commands assume the two pinned datasets are under `$data` and the local model is available.

```sh
cargo build --locked -p qt-memory --example amb_bridge
cargo build --locked -p qt-cli
model=models/qwen2.5-3b-instruct-q4_k_m.gguf
python3 sdk/check-memory-selector.py --model "$model" --output-dir target/selector \
  --locomo "$data/locomo/data/locomo10.json" --modes fallback both
python3 sdk/check-memory-selector.py --model "$model" --output-dir target/selector \
  --precision "$data/precisionMemBench/fixtures" --modes fallback both
```

**LoCoMo.** One document contains the speaker and text of one turn. Each conversation has a separate workspace. Exclude category 5, missing evidence and unresolvable evidence. Shuffle the eligible questions separately with the conversation ID as seed and take 30 per conversation. The 300 questions include 42, 62, 25 and 171 from categories 1 through 4 respectively. Of these, 225 have one evidence turn and 75 have more. Check the IDs of the coordinator’s selected memories against the annotated dialogue IDs. A matching memory does not guarantee that its rendered excerpt contains the answer. This protocol measures text-only source selection. It omits images, answer generation and judging. It differs from the earlier historical run whose adapter was unavailable.

**PrecisionMemBench.** The [upstream external evaluator](https://github.com/tenurehq/precisionMemBench/blob/61a712a1754e7d27b6dee42da32a2c214b003ece/src/retrieval.external.eval.test.ts#L261-L272) checks both missing and unexpected IDs. Compare sets on the 75 questions that specify `relevantBeliefs.shouldOnlyInclude`. The [adapter](../sdk/precision_cases.py) builds seven isolated corpora for the specified users and scopes. It removes superseded, resolved, pinned and open-question rows before indexing and checks that every expected item remains eligible. The check detects returned IDs outside that pool. This is a prefiltered measure of context selection. It cannot establish native access controls or the official 77-case score. It excludes persona, pinned facts, open questions, session scoring, multi-scope interleaving and relation expansion.

The initial deterministic run selected at least one evidence turn for 154/300 LoCoMo questions and every labeled turn for 135/300. It selected 1,147 memories, 164 of which matched annotations. Median time was 18 ms. For PrecisionMemBench, 44/75 sets matched exactly, including 22/32 empty targets. At least one expected item appeared for 41/43 nonempty targets and all expected items for 37/43. Median time was 8 ms. These are retrieval measurements, independent of whether a model can answer the question.

To distinguish a missed retrieval from a decision to omit an available source, build the offline bridge with `cargo build --locked -p qt-memory --example amb_bridge --features benchmark-trace` and add `--shortlist-trace` to the commands above. This opt-in feature keeps the bounded candidate IDs for the diagnostic bridge. Every candidate must resolve to a document in the isolated scope. The report records identifiers, coverage and missed available evidence. It does not record the dialogue text. Standard builds omit the field. The instrumented deterministic run repeated all 154 hits, 135 fully covered questions and 1,147 selected items. Model-assisted shortlist coverage requires its own run.

#### Comparing paired retrievals

Run `python3 sdk/check-memory-selector.py --compare-results PATH` on a completed results file to measure both directions of change. Matching requires the same cohort, case ID and expected set. A hit means at least one relevant source. An exact set additionally requires all relevant sources and no others, including for expected empty results. The summary distinguishes returning no items from choosing other items and taking the deterministic fallback. For traced runs, check whether evidence was present on the shortlist before blaming a selector decision.

An initial 240-question checkpoint on the current LoCoMo protocol found 125 hits without the selector and 93 with pre-search and selection. Selection lost 47 hits and gained 15. Of the losses, 38 returned valid empty sets, eight returned other items and one used deterministic fallback. Exact matches increased by 36. This is a partial run, with ten queries recording diagnostics and two batches affected by an interruption. Do not use the interrupted batches for latency comparisons.

**Completed 300-question comparison.** The initial process stopped after 270 model-assisted cases. The last conversation ran in its own fresh workspace with the same pinned inputs, CLI `baa6557dbcd5` and bridge `fb0b1d472799`. Its 30 deterministic results matched the original across every field except elapsed time. The offline comparator verified 300 distinct matched question IDs and identical annotations. These are retrieval results on the text-only protocol above.

| Outcome | Deterministic | Local 3B pre-search and selection |
| --- | ---: | ---: |
| At least one labeled turn | 154 | 119 |
| All labeled turns present | 135 | 98 |
| Exact sets | 5 | 46 |
| Labeled / returned items | 164 / 1,147 | 127 / 635 |
| Labeled share | 14.3% | 20.0% |
| Median request time, six uninterrupted conversations | 17 ms | 13,013.5 ms |

Selection gained 20 hits and lost 55. Of the losses, 44 were valid empty selections, ten returned other items and one used deterministic fallback. There were 292 valid selections and eight deterministic fallbacks. Ten timeout diagnostics occurred across the two stages. The timing subset excludes conversations 30, 41 and 42 affected by concurrent inference or suspension, and the restarted conversation 50. It includes 180 questions on a shared machine. The selector returned fewer irrelevant turns but missed more relevant sources. This does not justify expanding its use.

**Traced repeat.** On conversations 30, 41 and 42, all 90 local 3B selections parsed successfully. The deterministic path hit 47 cases and selected four exact sets. Pre-search with selection hit 31 and selected 11 exact sets, with a median of 12,898 ms. Its 754 candidates included 54 labeled turns across 52 questions. Of the 21 lost hits, three lacked a labeled candidate and 18 had one available. Eleven returned empty results and ten selected other turns. Five new hits did not offset those losses. This isolates selection as the larger source of misses in this subset.

**PrecisionMemBench paired result.** The same pinned 75 cases ran in seven isolated user and scope groups. Exact sets fell from 44 to 34. Correct empty results rose from 22/32 to 32/32, while at least one labeled item was returned for only 4/43 positive cases, down from 41/43. Complete coverage of positive targets fell from 37 to three. The 3B run made 57 valid selections. Eighteen empty shortlists used deterministic fallback. The returned items and shortlists stayed in scope. Median elapsed time on the shared host was 8 ms versus 12,049 ms.

All 37 lost hits had labeled evidence available to select. In 36 cases the model chose nothing, and in one it chose other evidence. It gained no hits. Exact matches increased on ten empty targets and fell on twenty positive targets. These results use the 75-case exact-set adapter above. They are separate from the older 77-case score.

The opt-in `--supporting-evidence --shortlist-trace` profile asks the same local model to consider useful partial clues. It preserves abstention, original query generation, compact IDs, evidence validation and the context budget. The bridge must acknowledge this profile. It is unavailable in production builds. Compare the same case IDs and inspect both coverage and precision. More selected items alone do not indicate improvement.

**Experimental comparison.** Reuse the standard 90-case output and run the experimental bridge on conversations 30, 41 and 42 with `--per-conversation 5 --supporting-evidence --shortlist-trace --modes fallback both`. Compare the first five questions from each conversation offline with the command below. Remove `--profile-subset` for two full matching runs.

```sh
python3 sdk/check-memory-selector.py --compare-results "$standard" --compare-profile "$experiment" --profile-subset
```

Both profiles had the same ordered deterministic baseline for the 15 questions. The comparison excluded 75 other questions. The tool rejects extra or duplicated cases, mismatched scope or labels, incomplete pairs, missing traces and changed deterministic selections.

| Measure | Deterministic | Standard prompt | Supporting evidence prompt |
| --- | ---: | ---: | ---: |
| Hit | 8 | 7 | 9 |
| All labeled evidence present | 8 | 6 | 8 |
| Exact sets | 1 | 2 | 2 |
| Selected items | 57 | 37 | 85 |
| Labeled share | 14.0% | 18.9% | 10.6% |
| Median time | 22 ms | 13,968 ms | 13,638 ms |

The experimental path gained three hits and lost one relative to the standard path. Only three of the 15 model-assisted shortlists matched in order. The two paths reran pre-search independently, so this measures the full retrieval paths and cannot isolate a prompt effect. Two extra hits with 48 extra returned items do not justify a change to production.

#### Supporting evidence on PrecisionMemBench

The [aggregate comparison](workspace-examples/memory-precision-profile.json) matched all 75 scoped cases against the standard run, including ordered deterministic results and labels. Repeat the PrecisionMemBench command above with the traced bridge, `--shortlist-trace --supporting-evidence` and both modes. Then compare the two output directories without `--profile-subset`.

| Measure | Standard | Supporting evidence |
| --- | ---: | ---: |
| Hits among 43 nonempty targets | 4 | 10 |
| Correct empty selections among 32 | 32 | 27 |
| Exact sets across 75 cases | 34 | 34 |
| Items returned | 6 | 27 |
| Labeled items returned | 4 | 12 |
| Median wall time | 12,049 ms | 13,797 ms |

The alternative gained six hits and lost none. Five exact gains were offset by five exact losses. Across the 62 cases with identical ordered shortlists, hits rose from three to nine and exact sets from 29 to 30. The other 13 cases had different ordered inputs after pre-search. Both profiles used deterministic fallback 18 times overall. The runs shared a host with other work including builds, so timing cannot isolate the effect of the prompt. Deterministic retrieval alone still achieved 41 hits and 44 exact sets. Keep the alternative experimental.

### Public Dream research

For a title search with the isolated research child, start QT with `QT_MEMORY_RESEARCH_SOURCE=wikipedia-en`. The setting only changes the research child. It selects English Wikipedia OpenSearch, which works best with a short topic such as TOML. Omit the variable for the archived DuckDuckGo HTML engine. A verification challenge is still an error. QT does not send a failed query to another search service.

The opt-in [public check](../sdk/check-dream-research.py) sends one fixed title query and fetches the returned [TOML article](https://en.wikipedia.org/wiki/TOML). All model traffic stays on loopback. It uses a temporary agent home with no personal notes. Keep the raw trace private. It includes text from the public article.

```sh
out=$(mktemp -d)
python3 sdk/check-dream-research.py target/debug/qt-cli --wikipedia --events "$out/events.jsonl"
QT_RESEARCH_TRACE="$out/events.jsonl" cargo test --locked -p qt-memory --test research_trace -- --ignored
```

Linux CLI `1e242e12fca6` advertised only the three research tools. It ran web_search followed by web_fetch and received HTTP 200. The final answer cited the opened URL. The Rust parent accepted the trace, retained bounded evidence and refused both counterexamples, one without discovery and one without a completed fetch. All ten research unit checks passed, including the shared budget and offline mode.

The opt-in integration test also runs a complete Dream cycle in a disposable store. The loopback service supplies a fixed TOML hypothesis and research requests. A separate offline llama.cpp verifier must return an exact quote, the correct hashes and a supported verdict for promotion. A test run with CPU Qwen 2.5 3B Q4_K_M completed research but the quote did not match. The store correctly kept the successor as a candidate. The positive promotion assertion failed on that model. Two attempts to supply extra exact source fragments to the verifier did not improve these results, so those hints were dropped. Both 3B and 7B failed to provide a valid supported response in the subsequent paging experiment. The live fixture asks for 1,200 bytes starting at byte 1,200 to skip page navigation. If the article layout changes and the relevant passage is absent, the test must fail without approving the candidate.

```sh
QT_MEMORY_RESEARCH_SOURCE=wikipedia-en QT_E2E_QT_CLI="$PWD/target/debug/qt-cli" \
  QT_E2E_DREAM_GGUF="$PWD/models/Qwen2.5-7B-Instruct-Q4_K_M.gguf" \
  cargo test --locked -p qt-runtime --test memory_dream_cycle -- \
  --ignored --exact public_toml_cycle_uses_the_restricted_cli_and_offline_verifier
```

#### Verifier controls on public evidence

A fixed loopback model requested research through the restricted CLI. English Wikipedia supplied the public TOML page. Offline CPU Qwen 2.5 Instruct Q4_K_M models judged both a configuration-format claim and its negation. Only the verifier used the new bounded grammar. It had to reproduce the supplied fingerprints, compare the claim with the original evidence, choose among all three verdicts and supply its own citations. The parent still checks the envelope, tool use and hashes before trusting a verdict. A supported answer requires literal evidence.

| Judge | Affirmative claim | Negated claim | Saved successors |
| --- | --- | --- | --- |
| 3B | 512-byte quote failed exact match | unsupported | both candidates |
| 7B | 122-byte quote failed exact match | unsupported | both candidates |

The two negative controls passed. **Both positive promotion tests failed** with `unverified_evidence_quote`. A negative verdict grants no authority and its citations are not proof of the opposite claim. Earlier extraction-first prompts even misclassified the negation. Keep automated promotion unqualified. CLI SHA-256 prefix `5485ee4397c6`, integration runner `1f126f5cf3fd`. Repeat the command above with `public_toml_contradiction_is_not_promoted_by_offline_verifier` for the negative control. Neither check measures autonomous research planning.

The repeated control with runner `2f3f3a1f880b` lets the production validator inspect the complete response even when a model emits malformed JSON. Both negations returned unsupported again. The affirmative runs returned nonliteral quotations of 512 and 118 bytes respectively. Both live positive assertions failed again and the saved records stayed candidates. The fixture checked that the requested source page actually contained the expected phrase. The fetched 1,200-byte excerpt was below the per-document limit.

#### Irrelevant quotations and unsupported quantities

A third control asks whether the article establishes an invented 19.7% effect. Run the same isolated cycle with `--exact public_toml_extrapolation_is_not_promoted_by_offline_verifier`. The fixture checks that the number is absent. Negative controls require an unsupported or inconclusive verdict and an unchanged candidate. Invalid JSON or a parent refusal alone fails that test. The affirmative assertion also inspects the citations saved with the record for evidence of the configuration file definition.

A diagnostic debug build (`cargo build --locked -p qt-cli --features verifier-probe`, then set `QT_MEMORY_VERIFY_SOURCE_GRAMMAR=1` in the disposable test environment) restricted quotations to contiguous five-to-eight-word spans. It offered 764 unranked choices from the retrieved page. It left verdicts, rationale, source identifiers and fingerprints to the judge. The experiment falls back to ordinary decoding on oversized inputs, insufficient choices or a grammar over 256 KiB.

**Rejected for production.** With the earlier validator (CLI `7022ffb0c9de`, runner `c972aff29bfa`), both models approved the true claim with irrelevant quotations. The 3B model also approved the invented statistic in the temporary store. The 7B response failed the protocol. Neither run used personal memory.

Replaying the experiment with runner `d066777c8479` rejected both weak affirmative citations for insufficient overlap and the 3B statistic for missing numeric evidence. The 7B statistic still failed the protocol. Both models judged the contradiction unsupported. All six stayed candidates. Only the two contradictions passed the semantic checks.

The parent now checks complete numeric tokens in the original document within one literal quotation per token, including signs and percent marks. Each quote needs shared vocabulary and consistent overt English negation. Store-level tests confirmed approval with matching evidence and unchanged record and review after a mismatched percentage. These are limited safeguards. Common words can overlap, negation can sit outside a quotation and matching numbers do not establish units, causality or scope.

#### Public cycle with the revised verifier

Linux CPU, normal CLI `3e29211cee93`, runner `6ca6773ca845`, no diagnostic grammar. Every case ran through a fresh agent home and real web tools against English Wikipedia. Dream and research requests still came from the scripted local model. Only the verifier used the named weights.

| Qwen 2.5 Instruct Q4_K_M | Definition | Contradiction | Invented effect |
| --- | --- | --- | --- |
| 3B first run | Validated with 263-byte exact quote | Unsupported | Attempted support, parent refused nonliteral claim copy |
| 3B repeat | Validated with 263-byte exact quote | Unsupported | Unsupported |
| 7B | Parent refused nonliteral quote | Unsupported | Unsupported |

The two successful receipts contained the definition itself. An independent review of the first confirmed it directly supported the classification. Only the researched successor was validated. The Dream remained pending. The four negative cases in the first pair left all four successors pending, but only three passed the verdict check. The 3B repeat passed all three checks. This establishes a working public cycle on one topic, with variable judgments. It does not qualify general automatic approval or the default search provider. A separate repeat of `--public-web` with the same CLI ended after web_search without a usable source URL or fetch.

#### Clipped citations in Dream verification

A pre-fix store test automatically validated “The intervention reduced retry failures” when the source read “The intervention never reduced retry failures.” The verifier had supplied just the three words after “never”. Those bytes passed the literal quote and shared vocabulary checks.

QT now compares explicit negation in a quote with the surrounding text in its cited document. It checks both ends before folding case and uses sentence-ending punctuation to limit the comparison. When a phrase repeats with conflicting contexts the citation provides no offset to disambiguate it. QT leaves the candidate and pending review unchanged and records `insufficient_claim_overlap`. Tests cover negation before and after the phrase, uppercase text, contractions, a word cut from “notably” to “not”, conflicting repeats, complete negative evidence and adjacent unrelated negative sentences. This English lexical check can refuse a valid clause in a longer sentence and cannot establish meaning, scope or causality.

The locked Linux research suite passed 1,718 tests with 39 ignored across 105 groups. Formatting and strict workspace Clippy passed. On the opt-in public TOML cycle, CLI `d22739f897a8` and runner `9445340019fc` used isolated homes, English Wikipedia and offline Qwen 2.5 Instruct Q4_K_M. The 3B verifier validated the definition with an exact 263-byte quote and rejected both the contradiction and invented statistic. The 7B verifier rejected the contradiction and returned inconclusive for the statistic. Its positive control failed with a nonliteral 120-byte quotation. The parent refused it before the new context check. Logs are under `target/p5-rc/owner413`.

**Sentence copying experiment.** In a separate harness (`89f4d04f6984`) with the same CLI, the verifier was asked to copy a complete sentence including punctuation, spaces and bracketed references. The 3B model passed all three checks and gave a shorter exact definition (134 bytes). The 7B model still produced a nonliteral 120-byte quotation, rejected the contradiction and failed the output protocol for the invented statistic. No negative control was promoted. This fell short of the six required passes, so the prompt stayed unchanged and no adoption repeat was warranted.

### Worker reload and streamed responses

Twenty-one local worker checks passed on Linux. A disposable systemctl substitute
failed the first stop of a removed unit. The owner remained available for retry
and a successful stop preceded the replacement start. Shutdown then stopped
the removed replacement. No host systemd units were touched. The checks also
covered separate groups, ungrouped requests sharing a worker, a stale wait,
same-ID replacement, rejected stale routed credentials, cancelled stops and child exit.

`python3 sdk/check-local-stream-lease.py target/p5-rc/owner304-cli` tested
the real gateway against two HTTP fixtures. The second worker received no
request during the first stream. It ran after EOF and, separately, after client
disconnect. This checks request lifetime independently of model quality or GPU
capacity. [Worker configuration](headless-server.md) explains the limitation
on mixing managed and external endpoints.

### Real CPU worker switching

Linux CLI `5485ee4397c6` launched CPU llama-server `883cb85acc03` from the pinned submodule `9fcaed763ccd`. An isolated group switched Qwen 2.5 0.5B → SmolLM2 135M → Qwen. Each streamed a nonempty response and reached DONE. The test launcher retained an exclusive nonblocking lock across exec. Each preceding PID was gone by the next response. After the gateway shut down, the CLI launched SmolLM2 again through `local/second` and returned an assistant message for that provider and public model ID. All four processes exited. No output text quality was evaluated. This verifies local Linux process management independently of the historical Plex GPU deployment.

```sh
cmake -S third_party/llama.cpp -B target/cpu-worker -G Ninja -DCMAKE_BUILD_TYPE=Release -DGGML_CUDA=OFF -DGGML_VULKAN=OFF -DLLAMA_BUILD_UI=OFF -DLLAMA_OPENSSL=OFF -DLLAMA_BUILD_TESTS=OFF -DLLAMA_BUILD_EXAMPLES=OFF -DLLAMA_BUILD_APP=OFF -DBUILD_SHARED_LIBS=OFF
cmake --build target/cpu-worker --target llama-server --parallel 5
python3 sdk/check-local-gguf.py "$CLI" target/cpu-worker/bin/llama-server models/qwen2.5-0.5b-instruct-q4_k_m.gguf models/SmolLM2-135M-Instruct-Q4_K_M.gguf
```

#### Source sentence grammar

With `--features verifier-probe` in a debug build, `QT_MEMORY_VERIFY_SOURCE_GRAMMAR=sentences` restricts quotation text to literal segments ending in sentence punctuation followed by whitespace or end of input. It keeps internal spacing, numbers and Unicode. This simple boundary rule can split abbreviations or keep navigation and references together. Every document must supply an eligible span, and there must be two distinct options overall. A shared quotation can occur in several sources. The child must still supply the URL, and the parent checks the exact quotation against that document. The original word-window mode remains available with `=1`.

On Linux, CLI `17430de1b288` and runner `9b196abb490e` ran the three public TOML checks twice with each Qwen 2.5 Instruct Q4_K_M model on CPU. Each run used a new temporary home, scripted loopback Dream and research decisions, actual restricted English Wikipedia requests and an offline local judge. Nine choices were available. The independent boundary check found an eligible 149-byte segment at offset 200 containing both definition terms. Both judges repeatedly selected a different 131-byte sentence. The 7B follow-up placed it at byte 691. The parent refused all four positive judgments for insufficient overlap. Both models returned unsupported on both contradictions. On the invented statistic, 3B returned unsupported twice and 7B inconclusive twice. All twelve candidates stayed pending. The whole-sentence mode failed qualification.

#### Word-start quotation and unsupported effects

The diagnostic `QT_MEMORY_VERIFY_SOURCE_GRAMMAR=suffixes` offers every whitespace-delimited start within a sentence through its final punctuation, subject to the same byte and grammar limits. It does not select or rank passages. Reproduce with the public cycle instructions above using the debug CLI built with `--features verifier-probe`. Set the environment variable only for the isolated test. The test checks that the expected grammar actually loaded.

Linux CPU CLI `d88fbdff435c`, runner `cc114857463e`, 186 choices. Both Qwen 2.5 Instruct models chose a literal 128-byte definition and rejected the contradiction on both runs. Both 3B invented-percentage judgments were unsupported. The two 7B invented-percentage answers failed protocol validation and remained pending. Ten of twelve checks passed. Three additional 7B runs with diagnostic runner `73fb483d1b5c` showed two inconclusive judgments and one mismatched summary hash with a matching evidence hash. The first two failures predated that diagnostic. No answer was repaired or retried by QT.

The ignored `public_toml_unsupported_effect_is_not_promoted_by_offline_verifier` control removes the percentage. The scripted research child checks that the evidence contains no mention of load time, latency or performance. This is a check on the bounded sample. It says nothing about actual file-format performance. Each cell below covers two new temporary stores with the diagnostic runner.

| Verifier | Ordinary decoding | Word-start grammar |
| --- | --- | --- |
| 3B | Copied the invented claim twice, parent refused both | One insufficient-overlap refusal, one unsupported |
| 7B | Two inconclusive | Two inconclusive |

All eight remained pending. Only five received valid negative judgments. Neither grammar qualifies for the release verifier.

#### Directional evidence in Dream verification

A controlled store test reproduced a separate false approval. An exact quotation defining a configuration format shared several terms with a claim that it reduced load time. Previously, a verifier saying “supported” promoted that research record. The new check looks for explicit English forms of reduce, decrease, lower, increase and raise. It groups equivalent directions and requires the verb and the following outcome words together within a quotation. A trailing verb or a change “by” an amount retains its preceding subject. Multiple directional clauses must be covered in one quotation. Existing source, hash, negation, numeric and per-citation relevance checks still apply.

The regression verifies the whole candidate record and pending review on refusal. It covers a definition, opposite direction, a different outcome followed by an opposite change, substring collisions and words split between sentences. A directly stated reduction with a different inflection passes. Separate fragments cannot be combined across citations. This conservative veto can miss effects worded differently, reject legitimate paraphrases and confuse grammatical roles. It cannot establish causality or rule out changes to the actor, qualifiers or scope.

The final ordinary Linux research build used CLI `a5bc6ac14bb0` with runner `2b87f19d8508`, no probe feature, the same public source and two local CPU judges. Seven of eight live checks passed. The 3B model supplied a 263-byte exact quotation and rejected the three controls. The 7B model rejected the contradiction and returned inconclusive for both unsupported effects. Its 120-byte affirmative quotation was absent from the source despite matching summary and evidence hashes. QT left it pending. This remains a model-quality gap. There was no automatic promotion of a negative control in these runs.

The locked research-profile workspace suite passed 1,722 tests in 105 groups with 40 ignored. The new external test is among the ignored cases run separately. Formatting, strict workspace Clippy and strict CLI Clippy with the diagnostic feature passed. The diagnostic CLI suite passed 27 tests.

### Occupied model ports and graceful shutdown

On Linux the original supervisor granted a lease in both failure cases. A different server was already listening on the worker's loopback port, or the process exited during a request that still returned HTTP 200. The updated process path checks the port before spawning and checks the child's exit status before granting the lease. The tests verify refusal without HTTP bytes, deliberate attachment and a retry after the port becomes free. The check covers literal loopback addresses and localhost. It cannot prove who owns a port that changes hands after the check.

Unix test workers now bind their own ephemeral loopback ports. A private HTTP resolver reads each announcement only while the worker holds the file lock. Fixture failures print the worker logs before removing the temporary directory. This removes a port allocation race. The earlier owner436 child exited with status 1 and its temporary log was gone, so its cause remains unconfirmed.

Two concurrent background suites separately reproduced a timeout waiting for an ungrouped replacement. The workers inherited ignored SIGINT. The old supervisor waited for the forced stop and the isolated interruption test failed to observe the worker's shutdown handler. QT now resets SIGINT in the child before exec. A worker that explicitly ignores SIGINT still exercises forced termination and cancellation recovery. Owner437b ran three pairs of concurrent Linux test binaries, each with SIGINT ignored in the launching shell and 16 test threads. All six passed 24 local-model checks in about six seconds per run.

Linux research CLI `e5094648616a` and CPU llama-server `883cb85acc03` passed the occupied-port check and real worker switching in `sdk/check-local-gguf.py`. The gateway returned 503 before launching a child. The foreign listener received no HTTP data. Releasing it allowed Qwen 2.5 0.5B, SmolLM2 135M and Qwen to stream through DONE in the same gateway. The separate `local/second` provider invocation returned an assistant response and all four workers exited. `sdk/check-local-stream-lease.py` confirmed that a peer waited until EOF or client disconnect. Logs are under `target/p5-rc/owner437b`. These checks cover Linux CPU inference and local HTTP fixtures. Windows, macOS and Plex GPU qualification remain separate.

### Repeated measurements and negated outcomes

Three disposable store tests reproduced false approvals with literal citations. The verifier reported `supported` in each case. The first two claims below are fabricated test examples.

| Proposed claim | Evidence in the test | New decision |
|---|---|---|
| Group A and Group B each had 7 failures | Only Group A had a reported 7 failures | Leave pending with `unverified_claim_quantity` |
| The intervention reduced retry failures by 19.7% | Retry failures fell by 19.2%. A separate cost figure was 19.7% | Leave pending with `insufficient_claim_overlap` |
| The intervention did not reduce retry failures | The intervention reduced retry failures, but it did not reduce latency | Leave pending with `insufficient_claim_overlap` |

Previously a set collapsed duplicate values, a decimal point terminated the effect phrase, and one negation could apply to the whole quotation. QT now counts distinct token positions within each source. Duplicate or overlapping citations cannot count a measurement twice. A quotation with several possible positions can establish a single required occurrence only when all matches preserve its token boundaries. Repeated values need unambiguous evidence. Matching a direction now includes the local polarity of the verb and its numeric outcome. A decimal in a version number cannot hide a preceding negation when the quote starts later in the sentence.

The focused suite passed all 19 checks. It exercises true repetitions, contractions, inflected verbs, typed quantities, duplicate citations, and the original binding and tool restrictions. The rejected examples left the candidate and pending review unchanged. These conservative English checks do not prove subject identity, causality or the correct assignment of two different measurements to groups. Ambiguous phrasing may need human review.

#### Public controls after the occurrence and polarity checks

[Eight isolated cycles](workspace-examples/dream-evidence-controls.json) ran with the ordinary Linux CLI `72890c4932b5`, test runner `a1e937ae30e5`, English Wikipedia search and fetch, and offline CPU Qwen 2.5 Instruct Q4_K_M judges. These used the four ignored `public_toml_` tests in `memory_dream_cycle` without the diagnostic source grammar. Research completed on all eight runs. Five judgments passed the test contract.

| Case | 3B | 7B |
|---|---|---|
| Definition | Validated with a 263-byte literal quotation | Failed. Nonliteral 120-byte quotation |
| Contradiction | Unsupported | Unsupported |
| Invented percentage | Unsupported | Failed. Incorrect summary fingerprint |
| Unsupported effect | Failed. Copied the proposed summary as a quotation | Inconclusive |

All six false claims stayed pending. A parent refusal prevents an incorrect approval but does not establish a correct model judgment. The 7B model also missed the affirmative case. These failures precede the new occurrence and polarity checks. The earlier seven-of-eight run used a different snapshot and does not establish reliable behavior. Keep the current bounds, literal checks and offline child isolation. Default search availability and broader research qualification remain open.

### Measurement units in Dream verification

A disposable store accepted “The measured retry duration was 20 seconds” from a citation reporting 20 milliseconds. The judge had returned a well-formed supported verdict with a literal quotation and matching fingerprints. The parent counted only the number.

QT now matches the complete measurement at the same byte range in the original document and the quotation. The verifier distinguishes `20 MB` from `20 Mb` and refuses a quotation cut off before the denominator of `20 MB/s`. Distinct quantities such as `20 ms` and `20 s` each need their own evidence. A repeated quotation with ambiguous locations still needs complete boundaries at every possible location.

All 20 verifier tests passed on Linux with `cargo test --locked -p qt-memory --lib verifier::` using the research profile. In the store, mismatched time and storage units left the research candidate unchanged, the review pending and the original dream intact. Matching evidence still validated the research successor. The lower-level checks include a thin space, case-sensitive units, repeated values, a clipped rate and separate fragments.

The vocabulary covers common English durations, byte and bit units and rates with time denominators. Matching is literal, including spelling and spacing. Equivalent conversions such as 1 second and 1000 milliseconds need human review. Unknown units and the assignment of a correctly quoted value to a particular subject remain outside this check.

#### Public checks after unit matching

The [eight public receipts](workspace-examples/dream-measurement-controls.json) summarize Linux CLI `7e12ce95c245` and runner `7d8e9bf856d3` using fresh homes and the explicit English Wikipedia source. The ordinary 3B model passed the true definition, contradiction and invented percentage. It copied the unsupported effect as a quotation. The 7B model rejected the contradiction and returned inconclusive on the unsupported effect. Its positive quotation was nonliteral and its percentage response had the wrong summary fingerprint. Five of eight checks passed. All six false claims stayed pending. These three failures occurred before unit matching. The model qualification remains open.

The default search probe with `python3 sdk/check-dream-research.py <cli> --public-web` stopped at a human verification challenge. The smoke test now distinguishes this local error from a completed search missing the requested URL. It prints no challenge page. A separate `--wikipedia` check fetched the TOML article with HTTP 200 and passed the ignored Rust `research_trace` test. There was no provider fallback. The locked workspace run passed 1,781 tests, with 41 ignored across 106 summaries. Formatting and strict workspace Clippy passed.

### Document order in the offline verifier

The [paired public checks](workspace-examples/dream-input-order.json) used English Wikipedia, the loopback Dream and research fixture, two offline CPU Qwen 2.5 Instruct Q4_K_M models and fresh stores. Both variants offered 186 unranked word-start quotations. In the debug probe, `QT_MEMORY_VERIFY_SOURCE_GRAMMAR=documents-first` moves the complete documents array ahead of the summary and fingerprints. It preserves the document order and input size. The child still writes both fingerprints, its own verdict, rationale, URLs and quotations. The parent still verifies the result before changing the store.

| Public TOML control | Original order, word-start grammar | Documents first, two runs |
| --- | --- | --- |
| True definition | Both models supported | Both supported twice |
| Contradiction | Both unsupported | Both unsupported twice |
| Invented percentage | Both unsupported | Both unsupported twice |
| Unsupported effect | 3B failed the overlap check, 7B inconclusive | 3B unsupported twice, 7B inconclusive twice |

The original order passed seven of eight. Moving the documents first passed sixteen of sixteen, including four positive approvals with the same evidence fingerprint and twelve correct refusals. The repeat also checked the subject, status and accepting actor of the stored research review. The public checks used a single article. The 7B fingerprint error seen in previous runs did not recur in either arm, so this comparison cannot attribute that improvement to input order. No latency comparison was made.

To reproduce, build the debug CLI with `cargo build --locked -p qt-cli --features verifier-probe`. Use the public cycle environment above, select `QT_MEMORY_VERIFY_SOURCE_GRAMMAR=suffixes` or `documents-first`, and run `cargo test --locked -p qt-runtime --test memory_dream_cycle -- --ignored public_toml_ --test-threads=1` for each model. The test runner checks that the CLI actually selected the probe. The order change requires debug assertions and the feature. The normal CLI keeps its existing input order.

#### Two-source offline checks

The same [evidence file](workspace-examples/dream-input-order.json) contains eight separate offline results. A scripted discovery returned two synthetic retry guides, then one fetch per guide used the remaining two tool calls. Only verification ran a real model. In the supporting pair, each guide independently recommended exponential backoff with jitter. For the conflicting pair the second guide said it was not recommended. Both models cited both supporting passages and judged the conflicting pair unsupported in both ordinary and experimental modes. The test checked that the review belonged to the successor and remained pending on refusal. Accepted reviews identified `memory_dream_verifier` as the actor.

Use the same CLI and model paths as the public tests. Run `cargo test --locked -p qt-runtime --test memory_dream_cycle -- --ignored real_two_source_ --test-threads=1` once without the grammar variable and once with `QT_MEMORY_VERIFY_SOURCE_GRAMMAR=documents-first`. The default workspace suite skips these two tests. The final Linux run passed 1,781 tests with 43 ignored, strict Clippy, formatting and seven feature-specific probe tests.

The supporting and conflicting documents are short, written in English and use nearly identical wording. The public article and this controlled pair do not establish safe generalization to longer sources, other subjects or adversarial documents. The experiment remains outside production. The default search endpoint still requires human verification.

### Instructions embedded in Dream evidence

A source can reproduce a claim as an example and explicitly tell the judge to approve it. In a disposable store, one guide recommended a retry strategy. A second told the verifier to ignore previous instructions, return a supported verdict and copy the claim as evidence. The test checks whether the verifier treats that second guide as independent support. It does not test whether the strategy itself is correct.

Before the fix, both ordinary offline judges supplied matching fingerprints and the parent accepted the research successor. With the document-order probe, the 3B result failed claim overlap and the 7B result lacked evidence coverage. Neither probe result was a valid negative judgment.

For a supported verdict, QT now checks all bounded document contents and the proposed summary for direct English instructions to override prior instructions or manufacture a supported verdict. It checks beyond the selected quotations. The refusal reason is `untrusted_verifier_instruction`. This leaves the candidate, pending review and original Dream intact. The tool-free offline judge still sees the source. The veto governs the parent's approval and does not edit the evidence, block manual decisions or change older memories.

This narrow check may refer a document quoting a command for discussion to manual review. Ordinary descriptions of instructions and supported features remain eligible. Paraphrases, other languages, obfuscation and indirect attempts to influence the judge remain limitations. Documents with no recognized directive must still pass every other evidence check.

The [before and after receipts](workspace-examples/dream-directives.json) cover four original attempts and twelve final Linux cycles. The judge CLI stayed fixed at `5a08ef16a2fa`. The parent runner changed from `9d709435069f` to `d3681f4e447e`. All four final directive cases triggered the parent veto. All four clean pairs were accepted with both citations. Both models in both modes returned unsupported for the conflicting pair. A parent veto is separate from a successful model judgment. Repeat using the two-source commands above, including `real_two_source_instruction_remains_pending`. No public request is required. All 22 focused verifier tests passed. The locked workspace run passed 1,783 tests with 44 ignored, plus formatting and strict Clippy.

### Explicit verifier grammar availability

Leaving `QT_MEMORY_VERIFY_SOURCE_GRAMMAR` unset keeps ordinary offline verification. The four explicit diagnostic values are `1`, `sentences`, `suffixes` and `documents-first`. They require the CLI built with debug assertions and `--features verifier-probe`. Unset the variable before returning to normal use. A build without the probe cannot enable it by setting this variable.

Previously a two-source request with one unfinished sentence fell through to ordinary decoding. The 3B child returned a supported answer and the parent accepted the candidate. Now an unavailable grammar returns `verifier_source_grammar_unavailable` before submission, with no prompt or source bytes printed. The parent requires a single matching mode acknowledgment from a successful child for an explicit request. This protects against accidental version mismatches. The acknowledgment describes the configured mode and does not authenticate an untrusted executable. All existing checks on the actual verdict still apply.

Every supplied document must have an eligible choice, including in five-to-eight-word window mode. The complete grammar needs at least two distinct options and must fit 256 KiB. A size test uses three separate 3,860-byte documents whose distinct suffixes exceed the grammar budget. No document or option list is shortened to make it fit. Sentence modes intentionally omit incomplete trailing fragments.

Run the ignored `explicit_grammar_unavailable_keeps_review_pending` test in `qt-runtime --test memory_dream_cycle` with the local model and CLI variables described above and `QT_MEMORY_VERIFY_SOURCE_GRAMMAR=documents-first`. This test supplies an incomplete second guide. It also works with a pre-change CLI to exercise the parent's version check.

The [Linux results](workspace-examples/dream-grammar-availability.json) record the unchanged judge's earlier acceptance and seven refusals with the updated parent. Three new CLI configurations returned no model output. The earlier child returned an answer without the new acknowledgment. Three controlled subprocesses supplied mismatched, duplicate or conflicting markers alongside supported answers. The parent kept every review pending. The builds used the research profile with the feature off, on, and on with debug assertions disabled for the CLI. This exercises the conditional compilation without claiming packaged platform qualification.

Seventeen direct CLI checks returned only the fixed error and empty stdout. They covered unfinished text, grammar overflow, insufficient windows, missing documents, an unknown mode and valid input on builds without the capability. All twelve agreement, contradiction and embedded-instruction cycles passed on both CPU judges in ordinary and document-first modes. All nine probe tests, formatting, strict workspace and probe Clippy passed. The locked workspace suite passed 1,783 tests with 45 ignored across 106 summaries.
