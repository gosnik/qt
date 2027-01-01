"""Check sibling removal guards with a delayed loopback run on private Xvfb."""
import argparse
import csv
import io
import json
import os
from pathlib import Path
import runpy
import subprocess
import tempfile
import threading
import time
from http.server import ThreadingHTTPServer

from qt_xvfb import Desktop, X, XT, child, fingerprint, private_display, window

Provider = runpy.run_path(str(Path(__file__).with_name("check-startup-abort.py")))["Provider"]


def check(binary, out):
    out.mkdir(parents=True, exist_ok=True)
    with (tempfile.TemporaryDirectory() as tmp, private_display(60) as (display, d),
          ThreadingHTTPServer(("127.0.0.1", 0), Provider) as server):
        server.requests, server.release = [], threading.Event()
        threading.Thread(target=server.serve_forever, daemon=True).start()
        root = Path(tmp)
        home, first, second, sessions = (root / n for n in ("agent", "project-first", "project-second", "sessions"))
        for p in (home, first, second, sessions):
            p.mkdir()
        for id_, title, project in (("first", "Running conversation", first), ("other", "Other conversation", second)):
            rows = [{"type": "session", "version": 3, "id": id_, "timestamp": "2026-01-01T00:00:00Z", "cwd": str(project)},
                    {"type": "session_info", "id": "name-" + id_, "parentId": None, "timestamp": "2026-01-01T00:00:01Z", "name": title}]
            (sessions / (id_ + ".jsonl")).write_text("".join(json.dumps(row) + "\n" for row in rows))
        second_bytes = (sessions / "other.jsonl").read_bytes()
        projects = home / "projects.json"
        projects.write_text(json.dumps({"projects": [{"path": str(first), "instructions": "Keep harbor instructions"}, {"path": str(second)}]}))
        (home / "models.json").write_text(json.dumps({"providers": {"openrouter": {"apiKey": "fixture", "baseUrl": f"http://127.0.0.1:{server.server_port}"}}}))
        (home / "settings.json").write_text(json.dumps({"defaultProvider": "openrouter", "defaultModel": "test/model", "retry": {"enabled": False}}))
        env = dict(HOME=tmp, PATH=os.environ["PATH"], DISPLAY=display, QT_CODING_AGENT_DIR=str(home), XDG_RUNTIME_DIR=tmp, WGPU_BACKEND="vulkan")
        def shot(ui, name):
            time.sleep(.8)
            path = out / (name + ".png")
            subprocess.run(["import", "-display", display, "-window", hex(ui.win), str(path)], check=True)
            return path
        def locate(ui, label, name="locator", min_x=0):
            path = shot(ui, name)
            data = subprocess.check_output(["tesseract", path, "stdout", "tsv"], stderr=subprocess.DEVNULL, text=True)
            words = list(csv.DictReader(io.StringIO(data), delimiter="\t"))
            wanted = label.lower().split()
            for i in range(len(words) - len(wanted) + 1):
                part = words[i:i + len(wanted)]
                if [w["text"].lower().strip(".,") for w in part] == wanted:
                    w = part[0]
                    x = int(w["left"]) + int(w["width"]) // 2
                    if x >= min_x:
                        return x, int(w["top"]) + int(w["height"]) // 2
            raise AssertionError(f"Cannot locate {label}: {path}")
        def title(expect):
            for _ in range(100):
                info = subprocess.check_output(["xwininfo", "-display", display, "-id", hex(ui.win)], text=True)
                if expect in info:
                    return
                time.sleep(.1)
            raise AssertionError(f"Project {expect} did not open")
        def type_text(text):
            for char in text:
                ui.key({" ": "space", ".": "period", "/": "slash", "-": "minus", "_": "underscore"}.get(char, char))
                time.sleep(.025)
        def chord(key):
            ctrl = X.XKeysymToKeycode(d, X.XStringToKeysym(b"Control_L"))
            code = X.XKeysymToKeycode(d, X.XStringToKeysym(key.encode()))
            XT.XTestFakeKeyEvent(d, ctrl, 1, 0)
            X.XFlush(d)
            time.sleep(.15)
            XT.XTestFakeKeyEvent(d, code, 1, 0)
            XT.XTestFakeKeyEvent(d, code, 0, 0)
            X.XFlush(d)
            time.sleep(.15)
            XT.XTestFakeKeyEvent(d, ctrl, 0, 0)
            X.XFlush(d)
        args = [binary, "--cwd", first, "--session-dir", sessions, "--session", sessions / "first.jsonl"]
        def visit_project(name):
            ui.click(170, 24)
            ui.click(*locate(ui, name, "breadcrumb"))
            title(name)
        def settings():
            ui.click(34, 24)
            ui.click(*locate(ui, "Project settings and SSH", "settings-menu"))
            shot(ui, "settings-list")
        with child(args, env=env, cwd=first) as app:
            ui = Desktop(d, window(display, app))
            time.sleep(1.5)
            ui.click(1036, 105)
            time.sleep(.5)
            ui.click(1035, 749)
            type_text("unsent harbor draft")
            draft_image = shot(ui, "draft")
            crop = out / "draft-crop.png"
            subprocess.run(["convert", str(draft_image), "-crop", "360x70+940+720", "-resize", "300%", "-negate", str(crop)], check=True)
            assert "harbor" in subprocess.check_output(["tesseract", crop, "stdout", "--psm", "6"], stderr=subprocess.DEVNULL, text=True).lower()
            visit_project("project-second")
            settings()
            data = json.loads(projects.read_text())
            old = next(p for p in data["projects"] if p["path"] == str(first))
            identity = old["identity"]
            ui.click(1267, 193)
            time.sleep(1)
            path = shot(ui, "draft-refusal")
            text = subprocess.check_output(["tesseract", path, "stdout"], stderr=subprocess.DEVNULL, text=True)
            assert "draft" in text.lower() or "save" in text.lower() or "active" in text.lower(), text
            assert not next(p for p in json.loads(projects.read_text())["projects"] if p["path"] == str(first)).get("hidden", False)
            visit_project("project-first")
            shot(ui, "draft-restored")
            ui.click(1010, 740)
            chord("a")
            ui.key("BackSpace")
            visit_project("project-second")
            settings()
            shot(ui, "clean-before-removal")
            ui.click(1267, 193)
            for _ in range(100):
                record = next(p for p in json.loads(projects.read_text())["projects"] if p["path"] == str(first))
                if record.get("hidden", False): break
                time.sleep(.1)
            else: raise AssertionError("Clean project was not hidden")
            assert record["identity"] == identity and record["instructions"] == "Keep harbor instructions"
            assert (sessions / "other.jsonl").read_bytes() == second_bytes
            assert json.loads((sessions / "first.jsonl").read_text().splitlines()[0])["cwd"] == str(first)
            shot(ui, "clean-removed")
        server.shutdown()
    print(f"{fingerprint(binary)} active and draft removal guards captured")


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("binary", type=Path)
    p.add_argument("output", type=Path)
    a = p.parse_args()
    check(a.binary.resolve(strict=True), a.output.resolve())
