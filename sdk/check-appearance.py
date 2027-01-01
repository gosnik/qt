"""Verify Appearance zoom and font filtering in a private desktop and home."""
import argparse
import csv
import io
import json
import os
from pathlib import Path
import subprocess as sp
import tempfile
import time

from qt_xvfb import Desktop, X, XT, child, private_display, window

p = argparse.ArgumentParser(description=__doc__)
p.add_argument("binary", type=Path)
p.add_argument("output", type=Path)
args = p.parse_args()
args.output.mkdir(parents=True, exist_ok=True)
with tempfile.TemporaryDirectory() as tmp, private_display(60) as (display, d):
    root = Path(tmp)
    home, project = root / "qt", root / "project-first"
    home.mkdir()
    project.mkdir()
    settings = home / "settings.json"
    settings.write_text(json.dumps({"gui": {"zoom": 1.5}}))
    env = dict(HOME=tmp, PATH=os.environ["PATH"], QT_CODING_AGENT_DIR=str(home),
               XDG_RUNTIME_DIR=tmp, DISPLAY=display, WGPU_BACKEND="vulkan")

    def shot(ui, name):
        time.sleep(.7)
        path = args.output / (name + ".png")
        sp.run(["import", "-display", display, "-window", hex(ui.win), path], check=True)
        return path

    def locate(ui, text):
        image = sp.check_output(["import", "-display", display, "-window", hex(ui.win), "png:-"])
        rows = csv.DictReader(io.StringIO(sp.check_output(
            ["tesseract", "stdin", "stdout", "--psm", "11", "tsv"], input=image,
            stderr=sp.DEVNULL).decode()), delimiter="\t")
        words = [r for r in rows if r["text"].strip()]
        needle = text.lower().split()
        for i in range(len(words) - len(needle) + 1):
            chunk = words[i:i + len(needle)]
            if [r["text"].lower() for r in chunk] == needle:
                return (int(chunk[0]["left"]) + int(chunk[0]["width"]) // 2,
                        int(chunk[0]["top"]) + int(chunk[0]["height"]) // 2)
        raise AssertionError("Missing label " + text)

    def click(ui, text):
        ui.click(*locate(ui, text))
        time.sleep(.6)

    def open_settings(proc):
        ui = Desktop(d, window(display, proc))
        X.XResizeWindow(d, ui.win, 1320, 990)
        X.XFlush(d)
        time.sleep(1.5)
        try:
            locate(ui, "General")
            return ui
        except AssertionError:
            pass
        click(ui, "chat")
        ui.click(1100, 800)
        ui.key("slash")
        for ch in "settings":
            ui.key(ch)
            time.sleep(.08)
        time.sleep(.6)
        ui.key("Return")
        time.sleep(.5)
        ui.key("Return")
        time.sleep(1.5)
        shot(ui, "settings-open")
        click(ui, "general")
        return ui

    with child([args.binary.resolve(), "--cwd", project, "--no-extensions"], env=env, cwd=project) as proc:
        ui = open_settings(proc)
        shot(ui, "startup")
        # A track click must save even when the scaled widget moves on release.
        ui.click(1012, 505)
        time.sleep(1.5)
        shot(ui, "track-click")
        clicked = json.loads(settings.read_text()).get("gui", {}).get("zoom", 1.)
        assert 0.5 <= clicked <= 2 and clicked != 1.5, clicked
        assert abs(clicked * 20 - round(clicked * 20)) < .001

        # Keyboard changes on the focused slider also persist.
        ui.click(984, 246)
        time.sleep(.6)
        ui.key("Right")
        time.sleep(1.3)
        keyboard = json.loads(settings.read_text()).get("gui", {}).get("zoom", 1.)
        shot(ui, "keyboard")
        assert keyboard == round(clicked + .05, 2), (clicked, keyboard)
        # Drag using the track's original physical bounds while the UI scales.
        # Capture the current position from the slider at the 105% layout.
        before = settings.read_bytes()
        XT.XTestFakeMotionEvent(d, -1, 986, 246, 0)
        XT.XTestFakeButtonEvent(d, 1, 1, 0)
        X.XFlush(d)
        time.sleep(.5)
        XT.XTestFakeMotionEvent(d, -1, 1010, 246, 0)
        X.XFlush(d)
        time.sleep(.7)
        shot(ui, "drag-live")
        assert settings.read_bytes() == before, "Zoom published before release"
        XT.XTestFakeButtonEvent(d, 1, 0, 0)
        X.XFlush(d)
        time.sleep(1.3)
        dragged = json.loads(settings.read_text()).get("gui", {}).get("zoom", 1.)
        assert dragged > keyboard and abs(dragged * 20 - round(dragged * 20)) < .001, (keyboard, dragged)
        # Filter each installed-family menu independently.
        click(ui, "Interface font")
        ui.click(*((1100, locate(ui, "Interface font")[1])))
        time.sleep(.5)
        shot(ui, "interface-open")
        x, y = locate(ui, "Filter fonts")
        ui.click(x + 40, y)
        for ch in "dejavu":
            ui.key(ch)
        time.sleep(.7)
        shot(ui, "interface-filter")
        click(ui, "DejaVu Sans")
        click(ui, "Code font")
        ui.click(1100, locate(ui, "Code font")[1])
        time.sleep(.5)
        x, y = locate(ui, "Filter fonts")
        ui.click(x, y)
        for ch in "dejavu":
            ui.key(ch)
        time.sleep(.5)
        click(ui, "DejaVu Sans Mono")
        time.sleep(1.3)
        saved = json.loads(settings.read_text())
        assert saved["gui"]["fontFamily"] == "DejaVu Sans", saved
        assert saved["gui"]["monoFontFamily"] == "DejaVu Sans Mono", saved
        shot(ui, "fonts-saved")
    with child([args.binary.resolve(), "--cwd", project, "--no-extensions"], env=env, cwd=project) as proc:
        ui = open_settings(proc)
        shot(ui, "restarted")
        assert json.loads(settings.read_text()) == saved
        click(ui, "Reset")
        time.sleep(1.3)
        reset = json.loads(settings.read_text()).get("gui", {})
        assert reset.get("zoom", 1.) == 1., reset
        assert reset["fontFamily"] == "DejaVu Sans" and reset["monoFontFamily"] == "DejaVu Sans Mono"
        shot(ui, "reset")
    print(f"PASS track click {clicked}, keyboard {keyboard}, drag {dragged}, font filters, restart and reset")
