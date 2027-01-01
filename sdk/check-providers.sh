#!/usr/bin/env bash
# Linux x86-64 conformance fixture. Only the freshly compiled test binary
# receives native trust, scoped to an isolated home and project.
set -euo pipefail
cd "$(dirname "$0")/.."
root=$PWD
python3 sdk/native/generate_abi.py --check
target=$(realpath -m "${CARGO_TARGET_DIR:-target}")
cli="$target/debug/qt-cli"
guest="$target/wasm32-unknown-unknown/debug/qt_kinematics_wasm.wasm"
if [[ $(uname -sm) != "Linux x86_64" ]]; then
  echo "This fixture currently targets Linux x86-64." >&2
  exit 2
fi
if [[ ${1:-} != --built ]]; then
  cargo build -p qt-cli
  CARGO_PROFILE_DEV_DEBUG=0 cargo build --locked -p qt-kinematics-wasm --target wasm32-unknown-unknown
fi
cargo test -p qt-extensions native::tests::c_abi_conformance_fixture -- --ignored
dir=$(mktemp -d)
trap 'chmod -R u+w "$dir" && rm -rf -- "$dir"' EXIT
export QT_CODING_AGENT_DIR="$dir/home"
unset QT_SAFE_MODE
mkdir "$dir/project"
cp -R examples/providers/kinematics "$dir/fixture"
mkdir "$dir/fixture/providers"
src="$root/examples/providers/native/planar_2link"
cc -I sdk/native -std=c11 -Wall -Wextra -Werror "$src/planar_2link.c" "$src/test_planar_2link.c" -lm -o "$dir/test"
"$dir/test"
build_fixture(){
  cc -I "$root/sdk/native" -std=c11 -shared -fPIC "$@" "$src/planar_2link.c" -lm -o "$dir/fixture/providers/arm.so"
}
qt_workbench() { "$cli" workbench "$@"; }
install_fixture(){
  hash=$(qt_workbench pack "$dir/fixture" "$dir/$1.wspkg")
  qt_workbench install "$dir/$1.wspkg" "$hash"
  qt_workbench enable "$hash"
}
deny(){
  if "$@" >"$dir/unexpected" 2>"$dir/error"; then
    echo "Unexpected success running $*" >&2
    exit 1
  fi
}
build_fixture
qt_workbench componentize "$guest" "$dir/fixture/providers/arm.wasm"
cd "$dir/project"
install_fixture valid
request='{"lengths":[2,3],"angles":[0,1.5707963267948966]}'
invoke_arm(){ qt_workbench invoke example.kinematics.forward "$1"; }
deny invoke_arm "$request"
deny qt_workbench activate "$hash" compute.kinematics
QT_SAFE_MODE=1 deny qt_workbench select "$hash" wasm compute.kinematics
qt_workbench select "$hash" wasm compute.kinematics
invoke_arm "$request" > "$dir/wasm.json"
deny invoke_arm '{"lengths":[-1,2],"angles":[0,0]}'
QT_SAFE_MODE=1 deny invoke_arm "$request"
qt_workbench select "$hash" --trust-native compute.kinematics
invoke_arm "$request" > "$dir/native.json"
python3 - "$dir" <<'PY'
import json, sys
from pathlib import Path
for path in ("native.json", "wasm.json"):
    value = json.loads((Path(sys.argv[1]) / path).read_text())
    assert abs(value["x"] - 2) < 1e-12 and abs(value["y"] - 3) < 1e-12, value
    print(path, value)
PY
qt_workbench revoke example.kinematics
deny invoke_arm "$request"
build_fixture -DQT_PROVIDER_INVALID_ABI
install_fixture incompatible
qt_workbench select "$hash" --trust-native compute.kinematics
deny invoke_arm "$request"
grep -qi 'abi' "$dir/error"
build_fixture -DQT_PROVIDER_TEST_INTERRUPTION
install_fixture interrupted
qt_workbench select "$hash" --trust-native compute.kinematics
invoke_arm "$request" && exit 1 || test "$?" -eq 77
qt_workbench jobs > "$dir/jobs.json"
interrupted=$(python3 - "$dir/jobs.json" <<'PY'
import json, sys
with open(sys.argv[1]) as history:
    jobs = json.load(history)
assert [j["outcome"] for j in jobs] == ["succeeded", "succeeded", "failed", "interrupted"]
assert len({j["request_id"] for j in jobs}) == 4
assert len({j["input_digest"] for j in jobs}) == 1
print(jobs[-1]["request_id"])
PY
)
deny invoke_arm "$request"
grep -qi 'quarantined' "$dir/error"
deny qt_workbench acknowledge wrong-id
qt_workbench acknowledge "$interrupted"
deny qt_workbench acknowledge "$interrupted"
qt_workbench jobs | grep -q 'acknowledged'
echo 'Native and Wasm conformance passed'
