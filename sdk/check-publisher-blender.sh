#!/usr/bin/env bash
# Verify an actual QT production sheet for the original Field Notes cut.
set -euo pipefail
sheet=$(realpath "${1:?supply the Field Notes production sheet}")
adapter=$(realpath "$(dirname "$0")/publisher-blender.py")
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
run_blender() {
    "${BLENDER:-blender}" --background --factory-startup --disable-autoexec --python-exit-code 1 "$@"
}
run_blender --python "$adapter" -- "$sheet" "$work/edit.blend"
cat > "$work/note.py" <<'PY'
import bpy
s = bpy.context.scene
assert s.frame_end == 864 and s.render.fps == 24
assert sorted((m.frame, m.name) for m in s.timeline_markers) == [
    (1, "QT 001 Grid"), (289, "QT 002 Type"), (577, "QT 003 Colour")]
s.timeline_markers.new("Note: Hold the type card longer", frame=313)
bpy.ops.wm.save_as_mainfile(filepath=bpy.data.filepath)
s.timeline_markers["QT 002 Type"].frame += 1
bpy.ops.wm.save_as_mainfile(filepath=bpy.data.filepath + ".moved.blend")
PY
run_blender "$work/edit.blend" --python "$work/note.py"
run_blender --python "$adapter" -- "$sheet" "$work/edit.blend" --feedback "$work/feedback.json" --author Lee
python3 - "$work/feedback.json" "$sheet" <<'PY'
import hashlib, json, sys
from pathlib import Path
data = json.loads(Path(sys.argv[1]).read_bytes())
sheet = Path(sys.argv[2]).read_bytes()
assert data["sheet_sha256"] == hashlib.sha256(sheet).hexdigest()
assert data["markers"] == [
    {"beat_id": row["beat_id"], "frame": frame}
    for row, frame in zip(json.loads(sheet)["markers"], (1, 289, 577), strict=True)]
assert data["notes"] == [{"frame":313,"author":"Lee","text":"Hold the type card longer"}]
PY
if run_blender --python "$adapter" -- "$sheet" "$work/edit.blend.moved.blend" --feedback "$work/bad.json" --author Lee >"$work/error" 2>&1; then
    echo "Moved marker unexpectedly accepted" >&2
    exit 1
fi
grep -q 'Missing or moved QT marker' "$work/error"
test ! -e "$work/bad.json"
echo "Field Notes markers and feedback verified. Moved marker refused."
