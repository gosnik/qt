#!/usr/bin/env python3
"""Isolated formatted Page check for optional ATX closing hashes."""
import argparse
import os
from pathlib import Path
import runpy
import subprocess as sp
import sys
import time

from qt_xvfb import X, XT

parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("binary", type=Path)
parser.add_argument("output", type=Path)
args = parser.parse_args()
args.output.mkdir(parents=True, exist_ok=True)
editor = runpy.run_path(str(Path(__file__).with_name("measure-editor.py")))
raw = "## Café tide ##\r\n\r\nA **bright** harbor.\r\n"
with editor["desktop"](args.binary.resolve(), 60) as (ui, display, _, root):
    path = root / "project-first/article.md"
    path.write_bytes(raw.encode())
    editor["palette"](ui, "article")
    editor["palette"](ui, "compose")

    def key(k, modifier=None):
        if modifier:
            code = X.XKeysymToKeycode(ui.d, X.XStringToKeysym(modifier.encode()))
            XT.XTestFakeKeyEvent(ui.d, code, 1, 0)
            X.XFlush(ui.d)
            time.sleep(.12)
            ui.key(k)
            time.sleep(.23)
            XT.XTestFakeKeyEvent(ui.d, code, 0, 0)
            X.XFlush(ui.d)
        else:
            ui.key(k)
        time.sleep(.2)

    def copy():
        key("c", "Control_L")
        return sp.check_output([sys.executable, "-c",
            "import tkinter as t,sys; r=t.Tk(); r.withdraw(); "
            "sys.stdout.buffer.write(r.clipboard_get().encode())"],
            env=dict(os.environ, DISPLAY=display), timeout=3).decode()

    def expect(text):
        deadline = time.monotonic() + 8
        while path.read_bytes() != text.encode():
            if time.monotonic() > deadline:
                raise AssertionError(f"Unexpected Markdown bytes: {path.read_bytes()!r}")
            time.sleep(.1)

    def shot(name):
        time.sleep(.5)
        sp.run(["import", "-display", display, "-window", hex(ui.win),
                args.output / (name + ".png")], check=True)

    ui.click(400, 230)
    time.sleep(.4)
    key("Home", "Control_L")
    key("End", "Shift_L")
    shot("selected-heading")
    assert copy() == "Café tide", "Closing hashes leaked into the displayed selection"
    key("Right")
    key("1", "Shift_L")
    key("s", "Control_L")
    changed = raw.replace("tide ##", "tide! ##", 1)
    expect(changed)
    shot("edited-heading")
    key("z", "Control_L")
    key("s", "Control_L")
    expect(raw)
    # Enter at the visible end must land after the authored closing run.
    key("Home", "Control_L")
    key("End")
    key("Return")
    key("s", "Control_L")
    expect(raw.replace("tide ##\r\n", "tide ##\r\n\r\n", 1))
    shot("heading-enter")
    key("z", "Control_L")
    key("s", "Control_L")
    expect(raw)
    # Paragraph conversion removes both ATX delimiters.
    key("Home", "Control_L")
    ui.click(300, 151)
    time.sleep(.35)
    key("s", "Control_L")
    expect(raw.replace("## Café tide ##", "Café tide", 1))
    shot("paragraph")
    key("z", "Control_L")
    key("s", "Control_L")
    expect(raw)
    key("Home", "Control_L")
    key("End")
    key("space")
    key("x")
    key("s", "Control_L")
    shot("heading-space-x")
    expect(raw.replace("tide ##", "tide x ##", 1))
    key("z", "Control_L")
    key("s", "Control_L")
    expect(raw)
    assert not (path.parent / "novel.json").exists()
    print("PASS heading selection, end edit, Enter, paragraph conversion and exact CRLF undo")
