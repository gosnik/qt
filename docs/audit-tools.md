# Built-in tools audit

## 768259720719 · PLAN.md M5 Tools

Native owner is `crates/qt-core/src/tools`. Reference contracts are `reference/pi/packages/coding-agent/src/core/tools/{read,bash,edit,write,grep,find,ls,truncate}.ts`. The workspace log `target/redesign/bx-workspace-test.log` records passing schema and tool behavior tests; these establish tested native behavior, not exact Pi schema parity.

| Tool | Verified contract | Differences / follow-up |
| --- | --- | --- |
| read | path, offset and limit; 2,000 lines / 50 KiB; image attachment path | Native duplicate unchanged-read refusal is additional policy. Image processing is host dependent. Check intended policy before claiming identical behavior. |
| bash | command and timeout; tail truncation at 2,000 lines / 50 KiB, local full-output file, cancellation | Native advertises timeout_ms and workdir in addition to Pi. Remote path cannot promise a local full-output file. |
| edit | path and edits with oldText/newText matched against original; disjoint replacement, ambiguity and CRLF handling | Native advertises replace_all, absent from Pi. Legacy single-edit forms are also accepted. |
| write | path/content, parent creation, overwrite, workspace guard | Native approval and file guards add host policy. No schema difference found. |
| grep | pattern, path, glob, ignoreCase, literal, context, limit; 100 matches, 50 KiB, 500-character lines | Native additionally advertises type, output_mode, head_limit, offset, multiline, hidden and no_ignore. These are extensions to Pi's schema. |
| find | pattern, path, limit; 1,000 results and 50 KiB, ignore rules | Native additionally advertises type, directories, hidden and no_ignore. |
| ls | path and limit; 500 entries and 50 KiB | Native additionally advertises recursive, depth and ignore. |

The registry exposes the seven names in `registry.rs`; aliases such as read_text normalize to read. The host may restrict tool availability by profile and workspace, so a registered tool is not necessarily available to a given assistant. Native output wording and details can differ from Pi. The existing desktop tool cards consume results independently of the model-facing schema.

Retain the additional native fields and guards under the M5 scope. The loopback check below verifies the Pi field subset, not equality of schemas. Desktop execution is covered separately by the desktop parity work. The logged tests include `tool_set_and_schemas` and `parameter_schema_types`; the source review also found focused native tests for truncation, cancellation, guarded writes, edit ambiguity and search modes. No fresh desktop or provider run was performed for this audit.

### 768259720719 · Loopback schema evidence

Run `python3 target/p5-smoke/tools.py` from the repository root. The script uses `target/redesign/qt-cli`, a temporary HOME and agent directory, offline startup and a loopback-only OpenAI-compatible provider. It checks all seven advertised names, required fields, Pi field types and nested edit fields. The captured request schemas are in `target/p5-smoke/tools-schemas.json`. All assertions passed on the tested binary. The captured edit.edits.items.properties includes replace_all alongside oldText and newText. No real provider was contacted. Native additions observed in the request were bash timeout_ms/workdir, grep head_limit/hidden/multiline/no_ignore/offset/output_mode/type, find directories/hidden/no_ignore/type and ls depth/ignore/recursive.

## Milestone 5 register coverage

| Register ID | Evidence and limits |
| --- | --- |
| da3cfce0ca14 | `policy::tests::confines_relative_absolute_and_dotdot_paths`, `follows_symlinks_out_of_the_workspace`, `settings_layering_and_project_narrowing`, and `prompt_text_matches_archived_wording` passed in the workspace log. Bash workdir policy test passed. |
| 931fe71de67a | `tools::registry::tests::normalizes_argument_aliases`, `selection_filters_and_resolves_aliases`, `queued_mutations_run_after_approval`, and stale approval tests passed. Desktop toggle behavior was not re-exercised by this schema check. |
| 3586c631f8bf | Loopback schema capture above confirms native additions, including edit replace_all. Logged read repeated-read and resize tests, image resize, edit NFKC/CRLF/replace_all, grep modes, find types, ls recursion, and bash timeout/abort and output-file tests passed. Streaming UI was not independently checked here. |
| 20d0dcf58eb3 | Logged append creation, patch envelope and policy, clipboard planning/execution, path completion and package manager detection/plan tests passed. No external clipboard session was exercised. |
| 8355b39a206c | Logged public policy blocking local targets and offline mode, web_run validation and stateful search/open/click/find tests passed. No live web service was contacted. |
| 8a78e860e960 | `user_bash_is_recorded_excluded_and_cancellable` passed in the workspace log. No new interactive shell run was performed. |
| 050d1364115a | Logged `input::tests::mentions_are_extracted_and_expanded`, `input::tests::files_become_blocks_images_and_diagnostics`, and desktop scope-change restoration passed. Path completion tests passed. This check does not independently certify every desktop entry point. |

Evidence above refers to the existing workspace log and the isolated schema run. Other desktop verification is tracked in the desktop parity audit.
