#!/usr/bin/env bash
# Local fixtures only. The native test compiles and loads the repository C example.
set -euo pipefail
cd "$(dirname "$0")/.."
target=$(realpath -m "${CARGO_TARGET_DIR:-target}")
dir=$(mktemp -d)
trap 'rm -rf -- "$dir"' EXIT
export QT_CODING_AGENT_DIR="$dir/home"
export QT_WASM_HEALTHY_COMPONENT="$dir/arm.wasm"
cargo build --locked -p qt-cli
CARGO_PROFILE_DEV_DEBUG=0 cargo build --locked -p qt-kinematics-wasm --target wasm32-unknown-unknown
"$target/debug/qt-cli" workbench componentize \
  "$target/wasm32-unknown-unknown/debug/qt_kinematics_wasm.wasm" "$QT_WASM_HEALTHY_COMPONENT"
cargo test --locked -p qt-extensions --lib 'timings::' -- --ignored --nocapture --test-threads=1
