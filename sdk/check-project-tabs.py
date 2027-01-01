"""Exercise local project settings tabs on private Xvfb."""
import argparse
import csv
import io
import json
import os
import re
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
        (first / "reference.txt").write_text("reference contents\n")
        args = [binary, "--cwd", first]
        with child(args, env=env, cwd=first) as app:
            ui = Desktop(d, window(display, app))
            time.sleep(1)
            ui.click(170, 66)
            shot(ui, "threads")
            ui.click(*locate(ui, "Settings", "threads"))
            shot(ui, "general")
            ui.click(*locate(ui, "Files"))
            shot(ui, "files-empty")
            _, y = locate(ui, "Add file")
            ui.click(100, y)
            paste("reference.txt")
            ui.click(*locate(ui, "Add file"))
            time.sleep(1)
            _, y = locate(ui, "Add file")
            ui.click(100, y)
            paste("missing.txt")
            ui.click(*locate(ui, "Add file"))
            time.sleep(1)
            files_shot = shot(ui, "files-missing")
            text = subprocess.check_output(["tesseract", files_shot, "stdout"], stderr=subprocess.DEVNULL, text=True).lower()
            assert "reference.txt" in text and "19 bytes" in text and "missing.txt" in text.replace(". ", ".") and "missing" in text, text
            ui.click(*locate(ui, "Subagents"))
            ui.click(*locate(ui, "Add subagent"))
            shot(ui, "subagent-added")
            field(110, 131, "scout")
            field(110, 158, "openrouter/test-model")
            ui.click(*locate(ui, "Add to instructions"))
            general = shot(ui, "instruction-added")
            text = subprocess.check_output(["tesseract", general, "stdout"], stderr=subprocess.DEVNULL, text=True).lower()
            assert "scout" in text and "subagent" in text, text
            ui.click(*locate(ui, "Save"))
            for _ in range(80):
                data = json.loads(projects.read_text())
                record = next(p for p in data["projects"] if p["path"] == str(first))
                if len(record.get("files", [])) == 2 and record.get("subagents"): break
                time.sleep(.1)
            else: raise AssertionError("Settings were not saved")
            assert record["files"] == ["reference.txt", "missing.txt"], record
            assert record["subagents"][0]["name"] == "scout" and record["subagents"][0]["model"] == "openrouter/test-model", record
            assert "Use the scout subagent" in record["instructions"], record
            shot(ui, "saved")
            ui.click(170, 66)
            ui.click(*locate(ui, "Settings"))
            ui.click(*locate(ui, "Files"))
            reopened = shot(ui, "reopened-files")
            text = subprocess.check_output(["tesseract", reopened, "stdout"], stderr=subprocess.DEVNULL, text=True).lower()
            assert "reference.txt" in text and "missing.txt" in text.replace(". ", "."), text
            ui.click(*locate(ui, "Subagents"))
            shot(ui, "reopened-subagents")
            ui.click(*locate(ui, "Cancel"))
            ui.click(170, 24)
            ui.click(170, 159)
            shot(ui, "new-project-general")
            ui.click(*locate(ui, "Browse"))
            dialog = None
            for _ in range(60):
                tree = subprocess.check_output(["xwininfo", "-display", display, "-root", "-tree"], text=True)
                match = re.search(r'(0x[0-9a-f]+) "Project folder"', tree)
                if match:
                    candidate = int(match.group(1), 16)
                    info = subprocess.run(["xwininfo", "-display", display, "-id", hex(candidate), "-stats"], capture_output=True, text=True)
                    if "Map State: IsViewable" in info.stdout:
                        dialog = candidate
                        break
                time.sleep(.1)
            if dialog is None:
                (out / "zenity-result.txt").write_text("No Zenity dialog appeared in private Xvfb.\n")
            else:
                picker = Desktop(d, dialog)
                subprocess.run(["import", "-display", display, "-window", hex(dialog), str(out / "zenity.png")], check=True)
                chord("l")
                paste(str(second))
                picker.key("Return")
                time.sleep(1)
                picker.key("Return")
                time.sleep(1)
                Desktop(d, ui.win)
                selected = shot(ui, "zenity-selected")
                text = subprocess.check_output(["tesseract", selected, "stdout"], stderr=subprocess.DEVNULL, text=True)
                (out / "zenity-result.txt").write_text(text)
                assert "project-second" in text, text
        (out / "projects.json").write_text(json.dumps(data, indent=2))
    print(f"{fingerprint(binary)} project settings tabs captured")


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("binary", type=Path)
    p.add_argument("output", type=Path)
    a = p.parse_args()
    check(a.binary.resolve(strict=True), a.output.resolve())
