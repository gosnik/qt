"""Exercise session chooser and context inspector on private Xvfb."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import subprocess
import tempfile
import time
from qt_xvfb import Desktop, child, fingerprint, private_display, window


def check(binary, out, steps):
    out.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory() as tmp, private_display(60) as (display, d):
        root = Path(tmp)
        home, project, sessions = (root / x for x in ("agent", "project-first", "sessions"))
        for p in (home, project, sessions):
            p.mkdir()
        rows = [
            {"type": "session", "version": 3, "id": "first", "timestamp": "2026-01-01T00:00:00Z", "cwd": str(project)},
            {"type": "message", "id": "u", "parentId": None, "timestamp": "2026-01-01T00:00:01Z",
             "message": {"role": "user", "content": "Saved question"}},
            {"type": "message", "id": "a", "parentId": "u", "timestamp": "2026-01-01T00:00:02Z",
             "message": {"role": "assistant", "content": [{"type": "text", "text": "Saved answer"}],
                         "provider": "fixture", "model": "test", "usage": {}, "stopReason": "stop"}},
            {"type": "session_info", "id": "n", "parentId": "a", "timestamp": "2026-01-01T00:00:03Z", "name": "Saved thread"},
        ]
        session = sessions / "first.jsonl"
        session.write_text("".join(json.dumps(r) + "\n" for r in rows))
        env = dict(HOME=tmp, PATH=os.environ["PATH"], DISPLAY=display, QT_CODING_AGENT_DIR=str(home),
                   XDG_RUNTIME_DIR=tmp, WGPU_BACKEND="vulkan", PI_OFFLINE="1")
        with child([binary, "--cwd", project, "--session-dir", sessions, "--session", session], env=env, cwd=project) as app:
            ui = Desktop(d, window(display, app))
            def shot(name):
                time.sleep(.7)
                subprocess.run(["import", "-display", display, "-window", hex(ui.win), str(out / (name + ".png"))], check=True)
            shot("initial")
            hashes = {}
            for step in steps:
                name, value = step.split(":", 1)
                if name == "replace":
                    ui.key("a", "Control_L")
                    for c in value:
                        ui.key({" ": "space", "/": "slash", ".": "period", "-": "minus"}.get(c, c.lower()),
                               "Shift_L" if c.isupper() else None)
                        time.sleep(.15)
                elif name == "key":
                    ui.key(value)
                else:
                    ui.click(*map(int, value.split(",")))
                shot(name)
                if name in ("htmlsaved", "jsonsaved", "overwrite", "overwritejson"):
                    for path in (project / "session.html", project / "copy.jsonl"):
                        if path.exists():
                            digest = hashlib.sha256(path.read_bytes()).hexdigest()
                            if name.startswith("overwrite") and path.name in hashes:
                                assert hashes[path.name] == digest, f"Overwritten: {path.name}"
                            hashes.setdefault(path.name, digest)
            (out / "files.json").write_text(json.dumps({str(p.relative_to(root)): p.read_text(errors="replace")
                for p in root.rglob("*") if p.is_file() and p.suffix in (".jsonl", ".html")}, indent=2))
    print(f"{fingerprint(binary)} session chooser screenshots captured")


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("binary", type=Path)
    p.add_argument("output", type=Path)
    p.add_argument("--step", action="append", default=[])
    a = p.parse_args()
    check(a.binary.resolve(strict=True), a.output.resolve(), a.step)
