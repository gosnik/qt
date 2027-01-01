#!/usr/bin/env python3
"""Isolated ordinary-Markdown footnote insertion and undo/redo gate."""
import argparse
import csv
import io
import os
from pathlib import Path
import runpy
import subprocess as sp
import sys
import time

from qt_xvfb import X, XT

p = argparse.ArgumentParser(description=__doc__)
p.add_argument("binary", type=Path)
p.add_argument("output", type=Path)
a = p.parse_args()
a.output.mkdir(parents=True, exist_ok=True)
editor = runpy.run_path(str(Path(__file__).with_name("measure-editor.py")))
raw = "Wind at sea.\r\n\r\n海 [^1] and [^2].\r\n\r\n[^1]: Earlier.\r\n"
inserted = "Wind[^3] at sea.\r\n\r\n海 [^1] and [^2].\r\n\r\n[^1]: Earlier.\r\n\r\n[^3]: North wind.\r\n"
revised = inserted.replace("North wind.", "Cold wind.")

with editor["desktop"](a.binary.resolve(), 60) as (ui, display, _, root):
    path = root / "project-first/article.md"
    path.write_bytes(raw.encode())
    editor["palette"](ui, "article")
    editor["palette"](ui, "compose")

    def key(k, modifier=None, modifier2=None):
        mods = [m for m in (modifier, modifier2) if m]
        for m in mods:
            code = X.XKeysymToKeycode(ui.d, X.XStringToKeysym(m.encode()))
            XT.XTestFakeKeyEvent(ui.d, code, 1, 0)
        if mods:
            X.XFlush(ui.d)
            time.sleep(.12)
        ui.key(k)
        if mods:
            time.sleep(.23)
        for m in reversed(mods):
            code = X.XKeysymToKeycode(ui.d, X.XStringToKeysym(m.encode()))
            XT.XTestFakeKeyEvent(ui.d, code, 0, 0)
        X.XFlush(ui.d)
        time.sleep(.25)

    def copy():
        key("c", "Control_L")
        time.sleep(.3)
        return sp.check_output([sys.executable, "-c",
            "import tkinter as t,sys; r=t.Tk(); r.withdraw(); "
            "sys.stdout.buffer.write(r.clipboard_get().encode())"],
            env=dict(os.environ, DISPLAY=display), timeout=5).decode()

    def shot(name):
        time.sleep(.5)
        sp.run(["import", "-display", display, "-window", hex(ui.win),
                a.output / (name + ".png")], check=True)

    def button(label):
        image = a.output / "toolbar.png"
        shot("toolbar")
        data = sp.check_output(["tesseract", image, "stdout", "--psm", "11", "tsv"],
                               text=True, stderr=sp.DEVNULL)
        words = [r for r in csv.DictReader(io.StringIO(data), delimiter="\t") if r["text"].strip()]
        for row in words:
            if "".join(c for c in row["text"].lower() if c.isalnum()) == label.lower():
                return int(row["left"]) + int(row["width"]) // 2, int(row["top"]) + int(row["height"]) // 2
        raise AssertionError(f"Missing toolbar button {label}")

    def expect(value):
        deadline = time.monotonic() + 10
        while time.monotonic() < deadline:
            if path.read_bytes() == value.encode():
                return
            time.sleep(.1)
        raise AssertionError(f"Unexpected Markdown bytes: {path.read_bytes()!r}")

    ui.click(400, 230)
    key("Home", "Control_L")
    for _ in range(4):
        key("Right")
    ui.click(*button("Footnote"))
    shot("footnote-popup")
    key("Escape")
    assert path.read_bytes() == raw.encode()
    key("f", "Control_L", "Alt_L")
    shot("footnote-keyboard")
    key("n", "Shift_L")
    for letter in [*"orth", "space", *"wind", "period"]:
        key(letter)
    key("Return")
    shot("footnote-inserted")
    expect(inserted)
    key("s", "Control_L")
    expect(inserted)
    key("Return", "Control_L")
    shot("definition")
    assert copy() == "North wind."
    key("Return", "Control_L")
    shot("reference")
    assert copy() == "3"
    key("f", "Control_L", "Alt_L")
    shot("footnote-edit")
    key("a", "Control_L")
    key("c", "Shift_L")
    for letter in [*"old", "space", *"wind", "period"]:
        key(letter)
    key("Return")
    key("s", "Control_L")
    expect(revised)
    assert copy() == "3", "Edited footnote lost its selected reference"
    key("Return", "Control_L")
    assert copy() == "Cold wind.", "Edited footnote definition was not copied"
    key("z", "Control_L")
    key("s", "Control_L")
    expect(inserted)
    key("y", "Control_L")
    key("s", "Control_L")
    expect(revised)
    key("z", "Control_L")
    key("s", "Control_L")
    expect(inserted)
    key("z", "Control_L")
    key("s", "Control_L")
    expect(raw)
    key("y", "Control_L")
    key("s", "Control_L")
    expect(inserted)
    key("f", "Control_L")
    for letter in "north":
        key(letter)
    key("a", "Control_L")
    assert copy() == "north", "Find did not receive Ctrl F"
    key("Escape")
    assert path.read_bytes() == inserted.encode()
    assert not list(path.parent.rglob("novel.json"))
    print("PASS: footnote popup cancel/insert/revise, save, copy, undo and redo")
