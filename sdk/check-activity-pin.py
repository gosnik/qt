"""Inspect thread organization on a private Xvfb display with disposable projects."""
import argparse
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import time
import threading
from http.server import ThreadingHTTPServer
from importlib.machinery import SourceFileLoader

Provider = SourceFileLoader("run_status", "sdk/check-run-status.py").load_module().Provider
from qt_xvfb import Desktop, X, XT, child, fingerprint, private_display, window


def check(binary, out, steps, failure=None):
    out.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory() as tmp, private_display(60) as (display, d), ThreadingHTTPServer(("127.0.0.1", 0), Provider) as server:
        server.posts = 1
        threading.Thread(target=server.serve_forever, daemon=True).start()
        root = Path(tmp)
        home, source, dest, sessions = (root / n for n in ("agent", "project-first", "project-second", "sessions"))
        for p in (home, source, dest, sessions):
            p.mkdir()
        (dest / "sentinel.txt").write_text("preserved fixture")
        for id_, title in (("first", "Moving thread"), ("second", "Other thread")):
            rows = [{"type": "session", "version": 3, "id": id_, "timestamp": "2026-01-01T00:00:00Z", "cwd": str(source)},
                    {"type": "message", "id": "user-" + id_, "parentId": None,
                     "timestamp": "2026-01-01T00:00:01Z", "message": {"role": "user", "content": title}},
                    {"type": "message", "id": "assistant-" + id_, "parentId": "user-" + id_,
                     "timestamp": "2026-01-01T00:00:02Z", "message": {"role": "assistant",
                     "content": [{"type": "text", "text": "Saved reply"}], "provider": "fixture",
                     "model": "test", "usage": {}, "stopReason": "stop"}},
                    {"type": "session_info", "id": "name-" + id_, "parentId": None, "timestamp": "2026-01-01T00:00:01Z", "name": title}]
            (sessions / (id_ + ".jsonl")).write_text("".join(json.dumps(r) + "\n" for r in rows))
        (home / "projects.json").write_text(json.dumps({"projects": [{"path": str(source)}, {"path": str(dest)}],
            "threads": {"first": {"pinned": True}}}))
        (home / "models.json").write_text(json.dumps({"providers": {"openrouter": {"apiKey": "fixture", "baseUrl": f"http://127.0.0.1:{server.server_port}"}}}))
        (home / "settings.json").write_text(json.dumps({"defaultProvider": "openrouter", "defaultModel": "test/model"}))
        env = dict(HOME=tmp, PATH=os.environ["PATH"], DISPLAY=display, QT_CODING_AGENT_DIR=str(home),
                   XDG_RUNTIME_DIR=tmp, WGPU_BACKEND="vulkan")
        with child([binary, "--cwd", source, "--session-dir", sessions], env=env, cwd=source) as app:
            ui = Desktop(d, window(display, app))
            def shot(name):
                time.sleep(.8)
                subprocess.run(["import", "-display", display, "-window", hex(ui.win), str(out / (name + ".png"))], check=True)
            shot("initial")
            if not steps and not failure:
                ui.click(170, 65)
                ui.click(90, 198)
                ui.click(1035, 106)
                ui.click(1100, 750)
                for c in "pinprobe": ui.key(c)
                ui.key("Return")
                time.sleep(3)
                shot("completed")
                ui.click(300, 865)
                shot("activity")
                assert server.posts == 2
                ui.click(40, 112)
                shot("pinned")
                ui.click(338, 33)
                ui.click(70, 258)
                time.sleep(.5)
                ui.click(160, 198)
                shot("move-menu")
                ui.click(175, 298)  # remove sidebar favourite only
                shot("unfavourite")
                ui.click(145, 228)
                ui.click(200, 304)
                shot("chooser")
                ui.click(445, 457)
                time.sleep(1.5)
                shot("moved")
                ui.click(287, 865)
                shot("moved-activity")
                moved = json.loads((sessions / "first.jsonl").read_text().splitlines()[0])
                assert moved["cwd"] == str(dest), moved
                def labels(name):
                    return subprocess.check_output(["tesseract", str(out / (name + ".png")), "stdout", "--psm", "6"], text=True, stderr=subprocess.DEVNULL).lower()
                result = labels("moved-activity")
                assert all(v in result for v in ("pinned", "project-second", "moving thread", "unpin")), result
                ui.click(338, 33)
                ui.click(170, 24)
                shot("project-menu")
                ui.click(165, 220)
                time.sleep(1)
                ui.click(32, 24)
                shot("settings-menu")
                ui.click(90, 245)
                shot("settings-list")
                session_before = (sessions / "first.jsonl").read_bytes()
                ui.click(218, 272)
                time.sleep(1)
                shot("removed")
                assert next(p for p in json.loads((home / "projects.json").read_text())["projects"] if p["path"] == str(dest)).get("hidden")
                ui.click(130, 112)
                shot("add-project")
                ui.click(50, 393)
                ui.key("o", "Control_L")
                shot("open-folder")
                for c in str(dest):
                    ui.key({"/": "slash", "-": "minus", "_": "minus", ".": "period"}.get(c, c), "Shift_L" if c == "_" else None)
                    time.sleep(.01)
                ui.key("Return")
                time.sleep(1.5)
                shot("readded")
                record = next(p for p in json.loads((home / "projects.json").read_text())["projects"] if p["path"] == str(dest))
                assert not record.get("hidden", False), record
                assert (sessions / "first.jsonl").read_bytes() == session_before
                assert (dest / "sentinel.txt").read_text() == "preserved fixture"
                ui.click(287, 865)
                shot("readded-activity")
                assert "pinned" not in labels("readded-activity"), labels("readded-activity")
                state = json.loads((home / "projects.json").read_text())
                dest_id = next(p["id"] for p in state["identities"] if p["path"] == str(dest))
                assert not state.get("project_threads", {}).get(dest_id, {}).get("first", {}).get("pinned", False), state
                (out / "observations.json").write_text(json.dumps({"binary": fingerprint(binary), "posts": server.posts - 1, "activity_pin": "followed inactive conversation", "sidebar_favourite": False, "removal_readd": "checked"}, indent=2))
                print("PASS Activity pin follows move and is cleared on project removal/readd")
                return


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("binary", type=Path)
    p.add_argument("output", type=Path)
    a = p.parse_args()
    check(a.binary.resolve(strict=True), a.output.resolve(), [], None)
