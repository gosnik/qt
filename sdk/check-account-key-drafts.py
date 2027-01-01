#!/usr/bin/env python3
"""Prove account-editor draft isolation on private X11 with fake keys."""
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import time

from qt_xvfb import Desktop, X, XT, child, private_display, window

binary, output = (Path(arg).resolve() for arg in sys.argv[1:])
output.mkdir(parents=True, exist_ok=True)
with tempfile.TemporaryDirectory() as tmp, private_display(60) as (display, d):
    home, project = Path(tmp) / "agent", Path(tmp) / "project-first"
    home.mkdir()
    project.mkdir()
    auth = home / "auth.json"
    auth.write_text(json.dumps({"version": 1, "providers": {
        "anthropic": {"apiKey": "originala"}, "openai": {"apiKey": "originalb"}
    }}))
    original = auth.read_bytes()
    env = dict(PATH=os.environ["PATH"], HOME=tmp, QT_CODING_AGENT_DIR=str(home),
               XDG_RUNTIME_DIR=tmp, DISPLAY=display, WGPU_BACKEND="vulkan")
    with child([binary, "--offline", "--cwd", project, "--no-extensions"],
               env=env, cwd=project) as proc:
        ui = Desktop(d, window(display, proc))
        time.sleep(1)

        def shot(name):
            time.sleep(.45)
            path = output / (name + ".png")
            subprocess.run(["import", "-display", display, "-window", hex(ui.win),
                            str(path)], check=True)
            return path

        def ctrl(key):
            code = X.XKeysymToKeycode(d, X.XStringToKeysym(b"Control_L"))
            XT.XTestFakeKeyEvent(d, code, 1, 0)
            X.XFlush(d)
            time.sleep(.15)
            ui.key(key)
            time.sleep(.2)
            XT.XTestFakeKeyEvent(d, code, 0, 0)
            X.XFlush(d)
            time.sleep(.35)

        def click(x, y):
            ui.click(x, y)
            time.sleep(.4)

        def enter(value):
            click(980, 263)
            ctrl("a")
            ui.key("BackSpace")
            for char in value:
                ui.key(char)
                time.sleep(.06)
            time.sleep(.45)

        def read_region(path, bounds):
            crop = subprocess.check_output([
                "convert", path, "-crop", bounds, "-resize", "300%", "png:-"
            ])
            text = subprocess.check_output([
                "tesseract", "stdin", "stdout", "--psm", "7"
            ], input=crop, stderr=subprocess.DEVNULL).decode().lower()
            return text.strip()

        def provider(name, expected):
            path = shot(name)
            text = read_region(path, "104x28+946+220")
            assert expected in text, (name, text)

        def unchanged(label, undo=True):
            if undo:
                click(980, 263)
                ctrl("z")
            click(980, 292)
            shot(label)
            assert auth.read_bytes() == original, label

        ctrl("comma")
        click(1045, 106)
        enter("unsavedkey")
        provider("draft", "anthropic")
        click(1034, 234)
        shot("choices")
        click(990, 295)
        provider("switched", "openai")
        unchanged("switch-save", undo=False)
        unchanged("switch-undo")
        click(1034, 234)
        click(990, 266)
        provider("returned", "anthropic")
        unchanged("return-undo")
        enter("abandoned")
        click(1055, 170)  # Close the Preferences section.
        shot("closed")
        click(1045, 106)
        provider("reopened", "anthropic")
        unchanged("close-save", undo=False)
        unchanged("close-undo")
        enter("hidden")
        click(974, 65)  # Companion hides the Settings tab.
        shot("hidden")
        click(1112, 65)
        provider("shown", "anthropic")
        unchanged("hidden-save", undo=False)
        unchanged("hidden-undo")
        enter("")
        unchanged("empty", undo=False)
        click(1034, 234)
        click(990, 295)
        provider("save-target", "openai")
        enter("replacement")
        click(980, 292)
        shot("saved")
        expected = json.loads(original)
        expected["providers"]["openai"]["apiKey"] = "replacement"
        assert json.loads(auth.read_bytes()) == expected, "wrong provider or omitted save"
        saved = auth.read_bytes()
        click(980, 263)
        ctrl("z")
        click(980, 292)
        cleared = shot("after-save-undo")
        assert "api key" in read_region(cleared, "130x25+947+251")
        assert auth.read_bytes() == saved
        print("PASS provider switch, Undo, close, hide, empty, targeted save")
