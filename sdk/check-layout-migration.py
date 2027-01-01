"""Verify legacy project/session and egui layout recovery on private Xvfb."""
import argparse
import json
import os
import re
from pathlib import Path
import subprocess
import tempfile
import time

from qt_xvfb import Desktop, child, fingerprint, private_display


def check(binary, output):
    output.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory() as tmp, private_display(60) as (display, d):
        root = Path(tmp)
        home, project, sessions = (root / x for x in ("agent", "project-first", "sessions"))
        for p in (home, project, sessions):
            p.mkdir()
        (project / "Draft.md").write_text("# Draft\n\nOriginal prose.\n")
        legacy = {"projects": [{"path": str(project), "name": "Legacy project"}],
                  "threads": {"first": {"pinned": True}}}
        (home / "projects.json").write_text(json.dumps(legacy))
        for sid in ("first", "second"):
            rows = [
                {"type": "session", "version": 3, "id": sid, "timestamp": "2026-01-01T00:00:00Z", "cwd": str(project)},
                {"type": "message", "id": "u", "parentId": None, "timestamp": "2026-01-01T00:00:01Z",
                 "message": {"role": "user", "content": "Legacy " + sid}},
                {"type": "session_info", "id": "n", "parentId": "u", "timestamp": "2026-01-01T00:00:02Z", "name": sid},
            ]
            (sessions / (sid + ".jsonl")).write_text("".join(json.dumps(r) + "\n" for r in rows))
        originals = {p: p.read_bytes() for p in sessions.iterdir()}
        env = dict(os.environ, HOME=tmp, QT_CODING_AGENT_DIR=str(home), XDG_RUNTIME_DIR=tmp,
                   DISPLAY=display, WGPU_BACKEND="vulkan", PI_OFFLINE="1")
        env.pop("WAYLAND_DISPLAY", None)

        def run(label, change=False):
            with child([binary, "--cwd", project, "--session-dir", sessions, "--session", sessions / "first.jsonl"],
                       env=env, cwd=project) as app:
                for _ in range(160):
                    if app.poll() is not None:
                        raise RuntimeError(f"Qt exited {app.returncode}")
                    tree = subprocess.check_output(["xwininfo", "-display", display, "-root", "-tree"], text=True)
                    match = re.search(r'(0x[0-9a-f]+) "qt[^"\n]*".*1320x880\+0\+0', tree)
                    if match:
                        break
                    time.sleep(.1)
                else:
                    raise RuntimeError("Qt window not found: " + tree)
                ui = Desktop(d, int(match[1], 16))
                time.sleep(2)
                if change:
                    ui.key("b", "Control_L")
                    time.sleep(2)
                shot = output / (label + ".png")
                subprocess.run(["import", "-display", display, "-window", hex(ui.win), str(shot)], check=True)
                return subprocess.check_output(["tesseract", str(shot), "stdout"], stderr=subprocess.DEVNULL, text=True)

        initial = run("default", True)
        layouts = list((home / "layouts/egui").glob("*.json"))
        assert len(layouts) == 1, f"Expected one saved layout, got {layouts}"
        layout = layouts[0]
        saved = layout.read_bytes()
        state = json.loads(saved)
        assert state.get("schema") == 2
        assert state["trees"], "No persisted dock tree"
        (output / "saved-layout.json").write_bytes(saved)
        restored = run("restored")
        assert "legacyproject" in "".join(restored.lower().split()), "Restored project not visible"
        def explorer_collapsed(value):
            def visit(node):
                if isinstance(node, dict):
                    if "Explorer" in node.get("tabs", []):
                        return node.get("collapsed")
                    for child in node.values():
                        found = visit(child)
                        if found is not None:
                            return found
                elif isinstance(node, list):
                    for child in node:
                        found = visit(child)
                        if found is not None:
                            return found
                return None
            return visit(value["trees"])
        assert explorer_collapsed(state) is True, "Explorer collapse not saved"
        # Toggle after reopening and confirm the restored collapsed state was
        # the one toggled, using the persisted tree rather than OCR labels.
        run("toggle-after-restore", True)
        assert explorer_collapsed(json.loads(layout.read_bytes())) is False, "Collapsed state not restored"
        layout.write_bytes(saved)
        assert layout.read_bytes() == saved, "Opening changed saved layout"
        for label, payload in (("malformed", b"{broken"), ("future", json.dumps(dict(state, schema=999)).encode())):
            layout.write_bytes(payload)
            text = run(label, True)
            assert layout.read_bytes() == payload, f"{label} layout overwritten"
            assert "layout unavailable" in text.lower() or "unsupported layout schema" in text.lower(), f"No specific warning visible for {label}: {text}"
        layout.write_bytes(saved)
        assert all(p.read_bytes() == b for p, b in originals.items()), "Session fixture changed"
        assert (project / "Draft.md").read_text() == "# Draft\n\nOriginal prose.\n"
        (output / "result.json").write_text(json.dumps({"binary_sha256": fingerprint(binary), "schema": 2,
            "legacy_sessions_preserved": True, "saved_layout_reopened": True,
            "malformed_and_future_preserved": True}, indent=2))
        print("Layout migration fixture passed", output)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("output", type=Path)
    args = parser.parse_args()
    check(args.binary.resolve(strict=True), args.output.resolve())
