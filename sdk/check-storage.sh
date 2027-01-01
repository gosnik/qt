#!/usr/bin/env bash
# Linux x86-64 conformance fixture for package-owned, revisioned state.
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
  cargo build -p qt-cli
fi

dir=$(mktemp -d)
trap 'chmod -R u+w "$dir" && rm -rf -- "$dir"' EXIT
export QT_CODING_AGENT_DIR="$dir/home"
unset QT_SAFE_MODE
mkdir "$dir/north" "$dir/south"

qt_workbench() { "$cli" workbench "$@"; }
deny() {
  if "$@" >"$dir/unexpected" 2>"$dir/error"; then
    echo "Unexpected success running $*" >&2
    exit 1
  fi
}
assert_reply() {
  local file=$1 revision=$2 name=$3 target=$4
  python3 - "$file" "$revision" "$name" "$target" <<'PY'
import json, sys
value = json.load(open(sys.argv[1]))
assert value["revision"] == int(sys.argv[2]), value
bookmarks = value["result"]["bookmarks"]
assert bookmarks == [{"name": sys.argv[3], "target": sys.argv[4]}], value
PY
}

package="$dir/bookmarks.wspkg"
hash=$(qt_workbench pack "$root/examples/workbenches/bookmarks" "$package")
qt_workbench install "$package" "$hash"
qt_workbench enable "$hash"

cd "$dir/north"
qt_workbench activate "$hash" plugin.storage
QT_SCRIPT_TIMINGS=1 qt_workbench invoke example.bookmarks.template '{}' > "$dir/template.json" 2>"$dir/cache.log"
grep -q 'qt-script AST miss' "$dir/cache.log"
grep -q 'qt-script AST hit' "$dir/cache.log"
python3 - "$dir/template.json" "$root/examples/workbenches/bookmarks/assets/note.md" <<'PYTHON'
import json, sys
from pathlib import Path
assert json.loads(Path(sys.argv[1]).read_text()) == {"result":Path(sys.argv[2]).read_text(),"revision":0}
PYTHON
qt_workbench invoke example.bookmarks.save \
  '{"revision":0,"bookmark":{"name":"North","target":"north.md"}}' > "$dir/north-save.json"
assert_reply "$dir/north-save.json" 1 North north.md

cd "$dir/south"
qt_workbench activate "$hash" plugin.storage
qt_workbench invoke example.bookmarks.save \
  '{"revision":0,"bookmark":{"name":"South","target":"south.md"}}' > "$dir/south-save.json"
assert_reply "$dir/south-save.json" 1 South south.md

cd "$dir/north"
# A timed-out script cannot advance storage or invalidate the prior activation.
deny env QT_SCRIPT_TIMEOUT_MS=1 "$cli" workbench invoke example.bookmarks.save \
  '{"revision":1,"bookmark":{"name":"Late","target":"late.md"}}'
grep -q 'script compilation or execution timed out' "$dir/error"
deny qt_workbench invoke example.bookmarks.save \
  '{"revision":0,"bookmark":{"name":"Stale","target":"stale.md"}}'
grep -q 'missing or stale storage revision' "$dir/error"
qt_workbench invoke example.bookmarks.list '{}' > "$dir/north-list.json"
assert_reply "$dir/north-list.json" 1 North north.md
deny env QT_SAFE_MODE=1 "$cli" workbench invoke example.bookmarks.list '{}'
grep -q 'command inactive in this project' "$dir/error"
qt_workbench revoke example.bookmarks
deny qt_workbench invoke example.bookmarks.list '{}'
grep -q 'command inactive in this project' "$dir/error"

cd "$dir/south"
qt_workbench invoke example.bookmarks.list '{}' > "$dir/south-list.json"
assert_reply "$dir/south-list.json" 1 South south.md

echo 'Package storage conformance passed'

# A generated candidate must be reviewed even with unchanged permissions.
cp -R "$root/examples/workbenches/bookmarks" "$dir/generated"
sed -i '/^state_schema/a generated = true' "$dir/generated/plugin.toml"
generated=$(qt_workbench pack "$dir/generated" "$dir/generated.wspkg")
qt_workbench install "$dir/generated.wspkg" "$generated"
qt_workbench enable "$generated"
review_key() {
  qt_workbench review "$1" | python3 -c 'import json,sys; r=json.load(sys.stdin); assert "init.rhai" in r["scripts"]; print(r["review_key"])'
}
deny qt_workbench activate "$generated" plugin.storage
grep -q 'Review required' "$dir/error"
key=$(review_key "$generated")
(cd "$dir/north" && deny qt_workbench activate "$generated" plugin.storage --reviewed "$key")
qt_workbench activate "$generated" plugin.storage --reviewed "$key"
deny qt_workbench activate "$generated" plugin.storage --reviewed "$key"
qt_workbench invoke example.bookmarks.list '{}' > "$dir/updated.json"
assert_reply "$dir/updated.json" 1 South south.md

# An ordinary candidate that changes grants must also be reviewed.
sed -i '/generated = true/d; s/request = \["plugin.storage"\]/request = ["plugin.storage", "graph.story.read"]/' "$dir/generated/plugin.toml"
changed=$(qt_workbench pack "$dir/generated" "$dir/changed.wspkg")
qt_workbench install "$dir/changed.wspkg" "$changed"
qt_workbench enable "$changed"
deny qt_workbench activate "$changed" plugin.storage graph.story.read
grep -q 'Review required' "$dir/error"
qt_workbench review "$changed" | python3 -c 'import json,sys; r=json.load(sys.stdin); assert r["added"] == ["graph.story.read"] and not r["removed"]'
qt_workbench activate "$changed" plugin.storage graph.story.read --reviewed "$(review_key "$changed")"
echo 'Package source and permission review passed'

# Exercise script limits through the installed command boundary. Each failure
# must leave the last successful state and its revision available to readers.
cp -R "$root/examples/workbenches/bookmarks" "$dir/faults"
cat >"$dir/faults/init.rhai" <<'RHAI'
fn activate() { #{views: [], layouts: []} }
fn recurse(n) { recurse(n + 1) }
fn run(ctx) {
    if ctx.command == "example.bookmarks.list" { return #{result: ctx.state}; }
    switch ctx.input.fault {
        "loop" => { loop {} },
        "recursive" => recurse(1),
        "filesystem" => read_file("ambient.txt"),
        "network" => http_get("https://example.invalid"),
        "shell" => shell("echo test"),
        "secret" => get_env("QT_TEST_CREDENTIAL"),
        "gpu" => gpu_submit([]),
        "ecs" => spawn_entity(#{}),
        "event" => { return #{result: 0, events: [#{topic: "repeat"}]}; }
        "callback" => { return #{result: 0, callbacks: ["run"]}; }
        "schedule" => { return #{result: 0, jobs: [ctx.command]}; }
        "request" => { return sdk::request("shell.execute", #{}); }
        "string" => { let s = "x"; for n in 0..14 { s += s; } },
        "result" => {
            let s = "x";
            for n in 0..12 { s += s; }
            let rows = [];
            for n in 0..20 { rows.push(s); }
            return #{result: rows};
        }
    }
    throw "unexpected fault mode";
}
RHAI
faults=$(qt_workbench pack "$dir/faults" "$dir/faults.wspkg")
qt_workbench install "$dir/faults.wspkg" "$faults"
qt_workbench enable "$faults"
qt_workbench activate "$faults" plugin.storage --reviewed "$(review_key "$faults")"
check_fault() {
  deny qt_workbench invoke example.bookmarks.save "{\"fault\":\"$1\"}"
  grep -Ei "$2" "$dir/error" || { cat "$dir/error" >&2; exit 1; }
  qt_workbench invoke example.bookmarks.list '{}' > "$dir/after-fault.json"
  assert_reply "$dir/after-fault.json" 1 South south.md
}
for fault in filesystem network shell secret gpu ecs; do
  check_fault "$fault" 'function not found'
done
for fault in event callback schedule; do
  check_fault "$fault" 'unexpected command response fields'
done
check_fault request 'missing command result'
check_fault loop 'operations'
check_fault recursive 'stack overflow'
check_fault string 'string.*(large|big|length)'
# Rhai may reject aggregate string storage before the transport cap.
check_fault result 'script request too large|string.*too large'
sed -i '1i import "../outside.rhai" as outside;' "$dir/faults/init.rhai"
forbidden=$(qt_workbench pack "$dir/faults" "$dir/forbidden.wspkg")
qt_workbench install "$dir/forbidden.wspkg" "$forbidden"
qt_workbench enable "$forbidden"
deny qt_workbench activate "$forbidden" plugin.storage
grep -Ei 'import|path|module|outside.rhai' "$dir/error"
qt_workbench invoke example.bookmarks.list '{}' > "$dir/after-import.json"
assert_reply "$dir/after-import.json" 1 South south.md
echo 'Script limit conformance passed'
