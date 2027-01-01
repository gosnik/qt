"""Exercise thread flags in a private Xvfb desktop with disposable sessions."""
import argparse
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
        for id_, title in (("first", "Visible thread"), ("second", "Archived thread")):
            rows = [
                {"type": "session", "version": 3, "id": id_, "timestamp": "2026-01-01T00:00:00Z", "cwd": str(project)},
                {"type": "session_info", "id": "name-" + id_, "parentId": None,
                 "timestamp": "2026-01-01T00:00:01Z", "name": title},
            ]
            (sessions / (id_ + ".jsonl")).write_text("".join(json.dumps(r) + "\n" for r in rows))
        flags = home / "projects.json"
        flags.write_text(json.dumps({"projects": [{"path": str(project)}],
                                     "threads": {"first": {"pinned": True}, "second": {"archived": True}}}))
        def effective():
            data = json.loads(flags.read_text())
            identity = next(p["identity"] for p in data["projects"] if p["path"] == str(project))
            return data.get("project_threads", {}).get(identity, {})
        env = dict(HOME=tmp, PATH=os.environ["PATH"], DISPLAY=display, QT_CODING_AGENT_DIR=str(home),
                   XDG_RUNTIME_DIR=tmp, WGPU_BACKEND="vulkan", PI_OFFLINE="1")
        def shot(ui, name):
            time.sleep(1)
            subprocess.run(["import", "-display", display, "-window", hex(ui.win), str(out / (name + ".png"))], check=True)
        def launch():
            return child([binary, "--cwd", project, "--session-dir", sessions], env=env, cwd=project)
        with launch() as app:
            ui = Desktop(d, window(display, app))
            shot(ui, "initial")
            for name, xy in steps:
                ui.click(*map(int, xy.split(",")))
                if name == "search":
                    for key in "archived":
                        ui.key(key)
                        time.sleep(.04)
                shot(ui, name)
                if name == "search":
                    ui.key("a", "Control_L")
                    ui.key("BackSpace")
                expected = {"unarchive": {}, "pinned": {"pinned": True}, "archived": {"archived": True}}
                if name in expected:
                    for _ in range(50):
                        state = effective().get("second", {})
                        if state == expected[name]:
                            break
                        time.sleep(.1)
                    assert state == expected[name], (name, state)
            (out / "flags-before-restart.json").write_text(flags.read_text())
        with launch() as app:
            ui = Desktop(d, window(display, app))
            shot(ui, "restart")
            ui.click(170, 66)
            shot(ui, "restart-threads")
            (out / "flags-after-restart.json").write_text(flags.read_text())
            assert effective() == {
                "first": {"pinned": True}, "second": {"archived": True}}
    print(f"{fingerprint(binary)} thread flag screenshots captured")


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("binary", type=Path)
    p.add_argument("output", type=Path)
    p.add_argument("--step", action="append", default=[], help="name:x,y")
    a = p.parse_args()
    check(a.binary.resolve(strict=True), a.output.resolve(), [s.split(":", 1) for s in a.step])
