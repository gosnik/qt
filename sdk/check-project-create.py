"""Exercise project creation and duplicate/missing-folder refusal on private Xvfb."""
import argparse
import csv
import io
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import time

from qt_xvfb import Desktop, X, XT, child, fingerprint, private_display, window


def check(binary, out):
    out.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory() as tmp, private_display(60) as (display, d):
        root = Path(tmp)
        home, first, second = (root / x for x in ("agent", "project-first", "project-second"))
        for path in (home, first, second): path.mkdir()
        projects = home / "projects.json"
        projects.write_text(json.dumps({"projects": [{"path": str(first), "instructions": "Original instructions"}]}))
        env = dict(HOME=tmp, PATH=os.environ["PATH"], DISPLAY=display, QT_CODING_AGENT_DIR=str(home),
                   XDG_RUNTIME_DIR=tmp, WGPU_BACKEND="vulkan", PI_OFFLINE="1")
        def shot(ui, name):
            time.sleep(.8)
            path = out / (name + ".png")
            subprocess.run(["import", "-display", display, "-window", hex(ui.win), str(path)], check=True)
            return path
        def locate(ui, label, name="locator"):
            path = shot(ui, name)
            data = subprocess.check_output(["tesseract", path, "stdout", "tsv"], stderr=subprocess.DEVNULL, text=True)
            words = list(csv.DictReader(io.StringIO(data), delimiter="\t"))
            wanted = label.lower().split()
            for i in range(len(words) - len(wanted) + 1):
                part = words[i:i + len(wanted)]
                if [w["text"].lower().strip(".,…") for w in part] == wanted:
                    w = part[0]
                    return int(w["left"]) + int(w["width"]) // 2, int(w["top"]) + int(w["height"]) // 2
            raise AssertionError(f"Cannot locate {label}: {path}")
        def chord(key):
            ctrl = X.XKeysymToKeycode(d, X.XStringToKeysym(b"Control_L"))
            code = X.XKeysymToKeycode(d, X.XStringToKeysym(key.encode()))
            XT.XTestFakeKeyEvent(d, ctrl, 1, 0); X.XFlush(d); time.sleep(.15)
            XT.XTestFakeKeyEvent(d, code, 1, 0); XT.XTestFakeKeyEvent(d, code, 0, 0); X.XFlush(d); time.sleep(.15)
            XT.XTestFakeKeyEvent(d, ctrl, 0, 0); X.XFlush(d)
        def paste(value):
            owner = subprocess.Popen([sys.executable, "-c", "import sys,tkinter as t;r=t.Tk();r.withdraw();r.clipboard_clear();r.clipboard_append(sys.argv[1]);r.update();r.after(15000,r.destroy);r.mainloop()", value], env=env)
            try:
                time.sleep(.5); chord("v"); time.sleep(.5)
            finally:
                owner.terminate(); owner.wait()
        def field(x, y, value):
            ui.click(x, y); chord("a"); paste(value)
        args = [binary, "--cwd", first]
        with child(args, env=env, cwd=first) as app:
            ui = Desktop(d, window(display, app))
            ui.click(170, 24)
            ui.click(*locate(ui, "New project", "breadcrumb"))
            shot(ui, "create-dialog")
            field(120, 144, str(first))
            field(120, 222, "New harbor")
            field(120, 287, "New harbor instructions")
            ui.click(*locate(ui, "Save"))
            time.sleep(1)
            path = shot(ui, "duplicate-refused")
            text = subprocess.check_output(["tesseract", path, "stdout"], stderr=subprocess.DEVNULL, text=True)
            assert "already" in text.lower(), text
            data = json.loads(projects.read_text())
            assert next(p for p in data["projects"] if p["path"] == str(first))["instructions"] == "Original instructions"
            field(120, 144, str(root / "missing"))
            ui.click(*locate(ui, "Save"))
            time.sleep(1)
            path = shot(ui, "missing-refused")
            text = subprocess.check_output(["tesseract", path, "stdout"], stderr=subprocess.DEVNULL, text=True)
            assert "missing" in text.lower() or "no such" in text.lower(), text
            data = json.loads(projects.read_text())
            assert len(data["projects"]) == 1 and data["projects"][0]["instructions"] == "Original instructions"
            field(120, 144, str(second))
            ui.click(*locate(ui, "Save"))
            for _ in range(150):
                data = json.loads(projects.read_text())
                created = next((p for p in data["projects"] if p["path"] == str(second)), None)
                info = subprocess.check_output(["xwininfo", "-display", display, "-id", hex(ui.win)], text=True)
                if created and "New harbor" in info:
                    break
                time.sleep(.1)
            else:
                raise AssertionError("Created project did not open")
            assert created["name"] == "New harbor" and created["instructions"] == "New harbor instructions", created
            ui.click(170, 66)
            path = shot(ui, "created-thread")
            crop = out / "created-thread-crop.png"
            subprocess.run(["convert", str(path), "-crop", "250x100+0+155", "-resize", "300%", str(crop)], check=True)
            text = subprocess.check_output(["tesseract", crop, "stdout"], stderr=subprocess.DEVNULL, text=True)
            assert "New thread" in text, text
            ui.click(34, 24)
            ui.click(*locate(ui, "Project settings and SSH", "workspace-menu"))
            shot(ui, "project-settings-list")
            ui.click(218, 273)
            time.sleep(.7)
            after = json.loads(projects.read_text())
            active = next(p for p in after["projects"] if p["path"] == str(second))
            assert not active.get("hidden", False) and active["identity"] == created["identity"]
            shot(ui, "active-remove-refused")
            (out / "created-project.json").write_text(json.dumps(created, indent=2))
        with child([binary, "--cwd", second], env=env, cwd=second) as app:
            ui = Desktop(d, window(display, app, compositor=True))
            info = subprocess.check_output(["xwininfo", "-display", display, "-id", hex(ui.win)], text=True)
            assert "New harbor" in info, info
            shot(ui, "reopened")
            data = json.loads(projects.read_text())
            restored = next(p for p in data["projects"] if p["path"] == str(second))
            assert restored["identity"] == created["identity"] and restored["instructions"] == created["instructions"]
    print(f"{fingerprint(binary)} project creation and refusals verified")


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("binary", type=Path)
    p.add_argument("output", type=Path)
    a = p.parse_args()
    check(a.binary.resolve(strict=True), a.output.resolve())
