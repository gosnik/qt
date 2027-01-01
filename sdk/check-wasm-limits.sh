#!/usr/bin/env bash
# Adversarial Wasm-only conformance fixture. It never grants native trust.
set -euo pipefail
cd "$(dirname "$0")/.."
target=$(realpath -m "${CARGO_TARGET_DIR:-target}")
cli="$target/debug/qt-cli"
guest="$target/wasm32-unknown-unknown/debug/qt_kinematics_wasm.wasm"
if [[ $(uname -sm) != "Linux x86_64" ]]; then
  echo "This fixture currently targets Linux x86-64." >&2
  exit 2
fi
if [[ ${1:-} != --built ]]; then
  cargo build -p qt-cli
fi
dir=$(mktemp -d)
cleanup(){
  CARGO_PROFILE_DEV_DEBUG=0 cargo build --locked -p qt-kinematics-wasm --target wasm32-unknown-unknown >/dev/null 2>&1 || true
  chmod -R u+w "$dir" && rm -rf -- "$dir"
}
trap cleanup EXIT
export QT_CODING_AGENT_DIR="$dir/home"
unset QT_SAFE_MODE
mkdir -p "$dir/project" "$dir/fixture/providers"
cp -R examples/providers/kinematics/. "$dir/fixture/"
# The package also declares the native alternative; it is never selected here.
touch "$dir/fixture/providers/arm.so"
qt_workbench() { "$cli" workbench "$@"; }
deny(){
  if "$@" >"$dir/unexpected" 2>"$dir/error"; then
    echo "Unexpected success running $*" >&2
    exit 1
  fi
}
install_and_select(){
  local name=$1 hash
  hash=$(qt_workbench pack "$dir/fixture" "$dir/$name.wspkg")
  qt_workbench install "$dir/$name.wspkg" "$hash"
  qt_workbench enable "$hash"
  (cd "$dir/project" && qt_workbench select "$hash" wasm compute.kinematics)
}
invoke_arm(){
  (cd "$dir/project" && qt_workbench invoke example.kinematics.forward '{"lengths":[2,3],"angles":[0,0]}')
}
run_fault(){
  local feature=$1 expected=$2 name=$3
  CARGO_PROFILE_DEV_DEBUG=0 cargo build --locked -p qt-kinematics-wasm --target wasm32-unknown-unknown --features "$feature"
  rm -f "$dir/fixture/providers/arm.wasm"
  qt_workbench componentize "$guest" "$dir/fixture/providers/arm.wasm"
  install_and_select "$name"
  deny invoke_arm
  grep -qi "$expected" "$dir/error"
}
run_fault wasm-test-fuel 'component sandbox failure' fuel
run_fault wasm-test-memory 'component sandbox failure' memory
run_fault wasm-test-host-budget 'component sandbox failure' host-budget
run_fault wasm-test-trap 'component sandbox failure' trap
run_fault wasm-test-oversized-output 'component result exceeds budget' oversized

# Component encoding must refuse a raw import outside the SDK WIT world. The
# normal component below then proves that this rejection did not contaminate a
# subsequent host invocation.
CARGO_PROFILE_DEV_DEBUG=0 cargo build --locked -p qt-kinematics-wasm --target wasm32-unknown-unknown --features wasm-test-denied-import
deny qt_workbench componentize "$guest" "$dir/denied-import.wasm"
grep -qi 'forbidden:ambient' "$dir/error"
CARGO_PROFILE_DEV_DEBUG=0 cargo build --locked -p qt-kinematics-wasm --target wasm32-unknown-unknown
rm -f "$dir/fixture/providers/arm.wasm"
qt_workbench componentize "$guest" "$dir/fixture/providers/arm.wasm"
install_and_select denied-import-recovery
# Tighten the parent deadline for an actual cold compile. An ordinary
# timeout is a terminal failure. It must not quarantine or replay the job.
QT_WASM_TIMEOUT_MS=1 deny invoke_arm
grep -qi 'component compilation or execution timed out' "$dir/error"
invoke_arm > "$dir/denied-import-recovery.json"
(cd "$dir/project" && qt_workbench jobs) > "$dir/jobs.json"
python3 - "$dir/jobs.json" "$dir/denied-import-recovery.json" <<'PYTHON'
import json, sys
with open(sys.argv[1]) as file:
    jobs = json.load(file)
assert [j["outcome"] for j in jobs[-2:]] == ["failed", "succeeded"]
assert jobs[-2]["provider_digest"] == jobs[-1]["provider_digest"]
assert jobs[-2]["request_id"] != jobs[-1]["request_id"]
with open(sys.argv[2]) as file:
    assert json.load(file) == {"x": 5.0, "y": 0.0}
PYTHON

# This uses the invocation-level test because the CLI owns an invocation's
# cancellation flag. The guest signals from inside `invoke`, then the test
# flips that flag while it is spinning and proves a healthy store survives.
CARGO_PROFILE_DEV_DEBUG=0 cargo build --locked -p qt-kinematics-wasm --target wasm32-unknown-unknown --features wasm-test-cancel-inflight
qt_workbench componentize "$guest" "$dir/cancel-inflight.wasm"
CARGO_PROFILE_DEV_DEBUG=0 cargo build --locked -p qt-kinematics-wasm --target wasm32-unknown-unknown
qt_workbench componentize "$guest" "$dir/healthy.wasm"
QT_WASM_CANCEL_COMPONENT="$dir/cancel-inflight.wasm" \
QT_WASM_HEALTHY_COMPONENT="$dir/healthy.wasm" \
cargo test -p qt-extensions workbench::wasm::tests::cancellation_interrupts_executing_guest_without_poisoning_other_stores -- --exact --ignored
QT_WASM_HEALTHY_COMPONENT="$dir/healthy.wasm" \
cargo test -p qt-extensions workbench::component_worker::worker_runs_kinematics_under_limits -- --exact --ignored
echo 'Wasm sandbox limit conformance passed'
