# Revision workflow fixture

The `examples/workbenches/revision` package is a deliberately small, user-driven
Markdown-review workflow. It has only the `plugin.storage` grant. It does not
read Markdown files, subscribe to file or event changes, start agents, or apply
changes. The caller supplies all artifact identity and revision evidence.

Install and activate it like the Bookmarks package, granting `plugin.storage`.
Every mutating request includes the current storage `revision`. A successful
mutation returns the next revision. A stale storage revision is rejected by the
host before publishing any state.

## Inspect a workflow

After activation, choose **Panels → Workspace packages → Reload project packages**
and **Panels → Revision workflow**. The dock refreshes committed state every
two seconds while visible. Select a run to inspect its evidence, review and
cancellation status. Arrows lead from inputs to dependent steps. Select a
step with Tab and Enter or follow **Requires** and **Used by** links.
The package supplies its own evidence. The host makes no independent claim
about the artifact or its contents.

## Commands

All commands are invoked through `qt-cli workbench invoke`. Commands other than
`show` and `cleanup` require the following binding fields. They must match the
values recorded by `start` exactly.

```json
{
  "run_id": "review-1",
  "artifact_id": "docs/guide.md",
  "artifact_revision": "sha256:...",
  "revision_evidence": "caller-observed revision receipt"
}
```

- `example.revision.workflow.start` creates a `collecting` run. It also
  requires the binding fields and `revision`.
- `example.revision.workflow.step` records one caller-supplied checklist step
  while the run is `collecting`. It requires `step_id` and `summary`.
  Optionally add `"depends_on":["scope","evidence"]` to record two inputs.
  Each ID must already exist in this run and appear only once in the array.
  Omitted dependencies leave the step independent. IDs and summaries must
  contain non-whitespace text.
- `example.revision.workflow.review` moves a `collecting` run to `reviewed`.
  It requires a `checklist` map in which `artifact_identity`,
  `revision_evidence`, `no_source_read`, and `outcome_reviewed` are all `true`.
  This is an explicit user acknowledgment. It does not access the
  artifact.
- `example.revision.workflow.complete` moves only a `reviewed` run to
  `completed`. It records no source mutation.
- `example.revision.workflow.cancel` moves a `collecting` or `reviewed` run to
  `cancelled`. It requires a non-empty `reason` and never changes source files.
- `example.revision.workflow.show` returns one run when given `run_id`, or all
  retained runs with `{}`. It does not require evidence and does not write state.
- `example.revision.workflow.cleanup` requires `revision` and an integer
  `limit` from 1 through 8. It removes at most that many oldest retained
  `completed` or `cancelled` runs. Cleanup is explicit. Starting a ninth run
  fails until a terminal run is removed.

At most eight runs are retained and each run accepts at most sixteen distinct
step IDs. Text fields accept up to 256 characters. The overall package storage limit can be reached earlier. A duplicate run ID or step ID, unknown run, mismatched artifact or
revision evidence, invalid checklist, stale transition, exhausted limit, or
attempt to clean an active-only set fails without changing state. A completed
or cancelled run cannot be transitioned again.

The state is package-owned and revisioned by the host, so it survives separate
CLI processes for the same project. It is intentionally scoped to the project
and uses the selected package generation for each step. The caller is responsible for
checking that the artifact still exists at the supplied revision.

Run the Linux conformance fixture against an already built CLI.

```sh
bash sdk/check-revision.sh --built
```
