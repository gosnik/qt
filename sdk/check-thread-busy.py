"""Verify moving an inactive but running thread is disabled on private Xvfb."""
import argparse
import json
import os
from pathlib import Path
import runpy
import subprocess
import tempfile
import threading
import time
from http.server import ThreadingHTTPServer
from qt_xvfb import Desktop, child, fingerprint, private_display, window

Provider = runpy.run_path(str(Path(__file__).with_name("check-startup-abort.py")))["Provider"]


def check(binary, out):
    out.mkdir(parents=True, exist_ok=True)
    with (tempfile.TemporaryDirectory() as tmp, private_display(60) as (display, d),
          ThreadingHTTPServer(("127.0.0.1", 0), Provider) as server):
        server.requests = []
        server.release = threading.Event()
        threading.Thread(target=server.serve_forever, daemon=True).start()
        root = Path(tmp)
        home, source, dest, sessions = (root / n for n in ("agent", "project-first", "project-second", "sessions"))
        for p in (home, source, dest, sessions):
            p.mkdir()
        for id_, title in (("first", "Moving thread"), ("second", "Other thread")):
            rows = [{"type": "session", "version": 3, "id": id_, "timestamp": "2026-01-01T00:00:00Z", "cwd": str(source)},
                    {"type": "message", "id": "u-" + id_, "parentId": None, "timestamp": "2026-01-01T00:00:01Z",
                     "message": {"role": "user", "content": title}},
                    {"type": "message", "id": "a-" + id_, "parentId": "u-" + id_, "timestamp": "2026-01-01T00:00:02Z",
                     "message": {"role": "assistant", "content": [{"type": "text", "text": "Saved reply"}],
                                 "provider": "fixture", "model": "test", "usage": {}, "stopReason": "stop"}},
                    {"type": "session_info", "id": "n-" + id_, "parentId": "a-" + id_,
                     "timestamp": "2026-01-01T00:00:03Z", "name": title}]
            (sessions / (id_ + ".jsonl")).write_text("".join(json.dumps(r) + "\n" for r in rows))
        (home / "projects.json").write_text(json.dumps({"projects": [{"path": str(source)}, {"path": str(dest)}],
            "threads": {"first": {"pinned": True}}}))
        (home / "models.json").write_text(json.dumps({"providers": {"openrouter": {
            "apiKey": "fixture", "baseUrl": f"http://127.0.0.1:{server.server_port}"}}}))
        (home / "settings.json").write_text(json.dumps({"defaultProvider": "openrouter", "defaultModel": "test/model"}))
        env = dict(HOME=tmp, PATH=os.environ["PATH"], DISPLAY=display, QT_CODING_AGENT_DIR=str(home),
                   XDG_RUNTIME_DIR=tmp, WGPU_BACKEND="vulkan")
        with child([binary, "--cwd", source, "--session-dir", sessions, "--session", sessions / "first.jsonl",
                    "--model", "openrouter/test/model", "STREAMING-MARKER"], env=env, cwd=source) as app:
            ui = Desktop(d, window(display, app))
            def shot(name):
                time.sleep(.7)
                subprocess.run(["import", "-display", display, "-window", hex(ui.win), str(out / (name + ".png"))], check=True)
            for _ in range(200):
                if server.requests:
                    break
                time.sleep(.1)
            assert len(server.requests) == 1
            ui.click(170, 66)
            shot("threads")
            ui.click(80, 226)
            shot("switched")
            ui.click(162, 173)
            shot("busy-menu")
            ui.click(210, 250)
            shot("disabled-click")
            assert len(server.requests) == 1
            state = {p.name: p.read_text() for p in sessions.glob("*.jsonl")}
            assert all(json.loads(text.splitlines()[0])["cwd"] == str(source) for text in state.values())
            (out / "sessions.json").write_text(json.dumps(state, indent=2))
            (out / "requests.json").write_text(json.dumps(server.requests, indent=2))
            ui.key("Escape")
            server.release.set()
            time.sleep(2)
            shot("unread")
            ui.click(72, 173)
            shot("seen")
        server.shutdown()
    print(f"{fingerprint(binary)} busy thread captured")


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("binary", type=Path)
    p.add_argument("output", type=Path)
    a = p.parse_args()
    check(a.binary.resolve(strict=True), a.output.resolve())
