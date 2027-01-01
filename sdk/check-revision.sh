#!/usr/bin/env bash
# Linux x86-64 conformance fixture for the user-driven revision workflow.
set -euo pipefail
cd "$(dirname "$0")/.."
root=$PWD
target=$(realpath -m "${CARGO_TARGET_DIR:-target}")
cli="$target/debug/qt-cli"

if [[ $(uname -sm) != "Linux x86_64" ]]; then
  echo "This fixture currently targets Linux x86-64." >&2
  exit 2
fi
if [[ ${1:-} != --built ]]; then
  cargo build --locked -p qt-cli
fi

dir=$(mktemp -d)
trap 'chmod -R u+w "$dir" && rm -rf -- "$dir"' EXIT
export QT_CODING_AGENT_DIR="$dir/home"
unset QT_SAFE_MODE
mkdir "$dir/project"

qt_workbench() { "$cli" workbench "$@"; }
deny() {
  if "$@" >"$dir/unexpected" 2>"$dir/error"; then
    echo "Unexpected success running $*" >&2
    exit 1
  fi
}
invoke() { qt_workbench invoke "$1" "$2"; }
command=example.revision.workflow
binding='"run_id":"review-1","artifact_id":"docs/guide.md","artifact_revision":"sha256:abc123","revision_evidence":"manual receipt 17"'

package="$dir/revision.wspkg"
hash=$(qt_workbench pack "$root/examples/workbenches/revision" "$package")
qt_workbench install "$package" "$hash"
qt_workbench enable "$hash"
cd "$dir/project"
qt_workbench activate "$hash" plugin.storage

invoke "$command.start" "{\"revision\":0,$binding}" > "$dir/start.json"
python3 - "$dir/start.json" <<'PY'
import json, sys
value = json.load(open(sys.argv[1]))
assert value['revision'] == 1 and value['result']['status'] == 'collecting', value
PY

# A new CLI process reads the same package-owned state. Duplicate and stale
# writes must fail without creating another run.
invoke "$command.show" '{"run_id":"review-1"}' > "$dir/reopened.json"
python3 - "$dir/reopened.json" <<'PY'
import json, sys
value = json.load(open(sys.argv[1]))
assert value['revision'] == 1 and value['result']['artifact_revision'] == 'sha256:abc123', value
PY
deny invoke "$command.start" "{\"revision\":1,$binding}"
grep -q 'duplicate run' "$dir/error"
deny invoke "$command.step" "{\"revision\":0,$binding,\"step_id\":\"scope\",\"summary\":\"Reviewed scope\"}"
grep -q 'missing or stale storage revision' "$dir/error"

invoke "$command.step" "{\"revision\":1,$binding,\"step_id\":\"scope\",\"summary\":\"Reviewed scope\"}" > "$dir/step.json"
deny invoke "$command.step" "{\"revision\":2,$binding,\"step_id\":\"scope\",\"summary\":\"Again\"}"
grep -q 'duplicate step' "$dir/error"
deny invoke "$command.review" "{\"revision\":2,$binding,\"checklist\":{\"artifact_identity\":true}}"
grep -q 'all explicit review checklist' "$dir/error"
deny invoke "$command.review" '{"revision":2,"run_id":"review-1","artifact_id":"docs/guide.md","artifact_revision":"sha256:changed","revision_evidence":"manual receipt 17","checklist":{"artifact_identity":true,"revision_evidence":true,"no_source_read":true,"outcome_reviewed":true}}'
grep -q 'artifact or revision evidence' "$dir/error"

checklist='"checklist":{"artifact_identity":true,"revision_evidence":true,"no_source_read":true,"outcome_reviewed":true}'
invoke "$command.review" "{\"revision\":2,$binding,$checklist}" > "$dir/review.json"
invoke "$command.complete" "{\"revision\":3,$binding}" > "$dir/complete.json"
deny invoke "$command.complete" "{\"revision\":4,$binding}"
grep -q 'completion requires a reviewed run' "$dir/error"
invoke "$command.cleanup" '{"revision":4,"limit":1}' > "$dir/cleanup.json"
python3 - "$dir/cleanup.json" <<'PY'
import json, sys
value = json.load(open(sys.argv[1]))
assert value['revision'] == 5 and value['result']['removed'] == ['review-1'], value
PY
deny invoke "$command.show" '{"run_id":"review-1"}'
grep -q 'unknown run' "$dir/error"

# Cancellation is another explicit terminal transition and has no source-file
# operation. The suite never creates or reads an artifact named in the evidence.
cancel_binding='"run_id":"review-2","artifact_id":"docs/cancel.md","artifact_revision":"sha256:def456","revision_evidence":"manual receipt 18"'
invoke "$command.start" "{\"revision\":5,$cancel_binding}" >/dev/null
invoke "$command.cancel" "{\"revision\":6,$cancel_binding,\"reason\":\"author withdrew review\"}" > "$dir/cancel.json"
deny invoke "$command.step" "{\"revision\":7,$cancel_binding,\"step_id\":\"late\",\"summary\":\"must fail\"}"
grep -q 'steps require a collecting run' "$dir/error"

# Retention is bounded and never silently discards an active run. An explicit
# cleanup of the cancelled run creates room again.
revision=7
for id in 3 4 5 6 7 8 9; do
  invoke "$command.start" "{\"revision\":$revision,\"run_id\":\"review-$id\",\"artifact_id\":\"docs/$id.md\",\"artifact_revision\":\"sha256:$id\",\"revision_evidence\":\"manual receipt $id\"}" >/dev/null
  revision=$((revision + 1))
done
deny invoke "$command.start" "{\"revision\":$revision,\"run_id\":\"review-10\",\"artifact_id\":\"docs/10.md\",\"artifact_revision\":\"sha256:10\",\"revision_evidence\":\"manual receipt 10\"}"
grep -q 'retained run limit reached' "$dir/error"
invoke "$command.cleanup" "{\"revision\":$revision,\"limit\":1}" > "$dir/retention-cleanup.json"
revision=$((revision + 1))
invoke "$command.start" "{\"revision\":$revision,\"run_id\":\"review-10\",\"artifact_id\":\"docs/10.md\",\"artifact_revision\":\"sha256:10\",\"revision_evidence\":\"manual receipt 10\"}" >/dev/null
revision=$((revision + 1))
for id in $(seq 1 16); do
  invoke "$command.step" "{\"revision\":$revision,\"run_id\":\"review-10\",\"artifact_id\":\"docs/10.md\",\"artifact_revision\":\"sha256:10\",\"revision_evidence\":\"manual receipt 10\",\"step_id\":\"step-$id\",\"summary\":\"bounded step $id\"}" >/dev/null
  revision=$((revision + 1))
done
deny invoke "$command.step" "{\"revision\":$revision,\"run_id\":\"review-10\",\"artifact_id\":\"docs/10.md\",\"artifact_revision\":\"sha256:10\",\"revision_evidence\":\"manual receipt 10\",\"step_id\":\"step-17\",\"summary\":\"must fail\"}"
grep -q 'step limit reached' "$dir/error"

echo 'Revision workflow conformance passed'
