#!/usr/bin/env python3
"""Check Compose and Focus at 200% zoom on a disposable Breakwater draft."""
import argparse
import json
from pathlib import Path
import runpy
import subprocess as sp
import time

from qt_novelist import copy
from qt_xvfb import X, XT

parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("binary", type=Path)
parser.add_argument("output", type=Path)
args = parser.parse_args()
args.output.mkdir(parents=True, exist_ok=True)
editor = runpy.run_path(str(Path(__file__).with_name("measure-editor.py")))
scope = editor["desktop"].__wrapped__.__globals__
base = scope["fixture"]
original = Path("crates/qt-novel/tests/fixtures/outline-breakwater.md").read_bytes()


def fixture(root, port, source):
    home = base(root, port, original)
    settings = json.loads((home / "settings.json").read_text())
    settings["gui"] = {"zoom": 2.0}
    (home / "settings.json").write_text(json.dumps(settings))
    return home


scope["fixture"] = fixture
with editor["desktop"](args.binary.resolve(), 60) as (ui, display, server, root):
    path = root / "project-first/article.md"

    def shot(name):
        time.sleep(.6)
        sp.run(["import", "-display", display, "-window", hex(ui.win),
                args.output / (name + ".png")], check=True)

    def key(name, modifier=None):
        ui.key(name, modifier)
        time.sleep(.12)

    def save(expected):
        key("s", "Control_L")
        deadline = time.monotonic() + 8
        while path.read_bytes() != expected:
            if time.monotonic() > deadline:
                raise AssertionError(("saved mismatch", path.read_bytes()[:130], expected[:130]))
            time.sleep(.1)

    def text(name):
        return sp.check_output(["tesseract", args.output / (name + ".png"), "stdout", "--psm", "11"],
                               text=True, stderr=sp.DEVNULL).lower()

    editor["palette"](ui, "article")
    editor["palette"](ui, "compose")
    shot("compose")
    labels = text("compose")
    assert "manuscript tools" in labels and "paragraph" in labels and "markdown" in labels, labels

    XT.XTestFakeMotionEvent(ui.d, -1, 700, 620, 0)
    for _ in range(3):
        XT.XTestFakeButtonEvent(ui.d, 5, 1, 0)
        XT.XTestFakeButtonEvent(ui.d, 5, 0, 0)
    X.XFlush(ui.d)
    shot("scrolled")
    assert "the signal" in text("scrolled")

    ui.click(120, 600)
    key("Home", "Control_L")
    key("Down")
    key("Down")
    for _ in "Astra":
        key("Right", "Shift_L")
    assert copy(ui, display) == "Astra"
    shot("selected")
    ui.click(528, 303)
    time.sleep(.4)
    bold = original.replace(b"Astra was", b"**Astra** was", 1)
    save(bold)
    shot("bold-mouse")
    assert copy(ui, display) == "Astra", "Mouse formatting lost selection"
    key("i", "Control_L")
    both = original.replace(b"Astra was", b"***Astra*** was", 1)
    save(both)
    shot("italic-keyboard")
    assert copy(ui, display) == "Astra", "Keyboard formatting lost selection"
    key("F10")
    shot("focus")
    key("End")
    key("x")
    focused = original.replace(b"Astra was", b"***Astra***x was", 1)
    save(focused)
    shot("focus-edit")
    key("Escape")
    shot("returned")
    assert path.read_bytes() == focused
    for expected in (both, bold, original):
        key("z", "Control_L")
        save(expected)
    assert not (path.parent / "novel.json").exists() and not server.streams
    shot("restored")
    print("PASS 200% Compose toolbar, selection, mouse bold, keyboard italic, Focus, save and undo")
