#!/usr/bin/env python3
"""Exercise focused Markdown passage editing on a private Xvfb display."""
import argparse
import json
import os
from pathlib import Path
import runpy
import subprocess as sp
import sys
import time

from qt_novelist import copy
from qt_xvfb import X, XT, fingerprint

parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("binary", type=Path)
parser.add_argument("output", type=Path)
parser.add_argument("--baseline", action="store_true", help="Record focused copy without editing")
args = parser.parse_args()
out = args.output.resolve()
out.mkdir(parents=True, exist_ok=True)
editor = runpy.run_path(str(Path(__file__).with_name("measure-editor.py")))
raw = "🌊 Before Café **tide** and [harbor](target) glow 🐚.\r\nSecond line.\r\n"
visible = "Café tide and harbor"

with editor["desktop"](args.binary.resolve(), 60) as (ui, display, _, root):
    path = root / "project-first/article.md"
    path.write_bytes(raw.encode())
    editor["palette"](ui, "article")
    editor["palette"](ui, "compose")

    def shot(name):
        time.sleep(.6)
        sp.run(["import", "-display", display, "-window", hex(ui.win), out / (name + ".png")], check=True)

    def key(k, mod=None):
        ui.key(k, mod)
        time.sleep(.12)

    def selection():
        return copy(ui, display)

    def save(expected):
        key("s", "Control_L")
        deadline = time.monotonic() + 6
        while path.read_bytes() != expected.encode():
            if time.monotonic() > deadline:
                raise AssertionError(("source differs", path.read_bytes(), expected.encode()))
            time.sleep(.1)

    ui.click(410, 209)
    key("Home", "Control_L")
    for _ in "🌊 Before ":
        key("Right")
    for _ in visible:
        key("Right", "Shift_L")
    shot("compose-selection")
    assert selection() == visible
    key("F10")
    shot("focused")
    header = sp.check_output(["convert", out / "focused.png", "-crop", "420x75+0+45",
                              "-resize", "300%", "png:-"])
    words = sp.check_output(["tesseract", "stdin", "stdout", "--psm", "6"],
                             input=header, stderr=sp.DEVNULL).decode()
    assert "selectedpassage4words" in "".join(c for c in words.lower() if c.isalnum()), words
    key("a", "Control_L")
    focused = selection()
    if args.baseline:
        (out / "baseline.json").write_text(json.dumps({
            "binary_sha256": fingerprint(args.binary.resolve()), "visible_selection": visible,
            "focused_copy": focused, "raw_markup_leaked": focused != visible,
        }, ensure_ascii=False, indent=2))
        assert path.read_bytes() == raw.encode()
        print("BASELINE focused copy:", repr(focused))
        raise SystemExit(0)
    assert focused == visible, repr(focused)
    key("Home")
    for _ in "Café ti":
        key("Right")
    key("x")
    changed = raw.replace("**tide**", "**tixde**", 1)
    save(changed)
    shot("edited")
    key("z", "Control_L")
    save(raw)
    key("y", "Control_L")
    save(changed)
    # Bold applies to the focused selection while retaining the surrounding markup.
    key("Home")
    for _ in "Café ":
        key("Right")
    for _ in "tixde":
        key("Right", "Shift_L")
    assert selection() == "tixde"
    ui.click(311, 141)  # Centered focused passage Bold toolbar
    time.sleep(.4)
    unbold = changed.replace("**tixde**", "tixde", 1)
    save(unbold)
    key("b", "Control_L")
    save(changed)
    key("Escape")
    editor["palette"](ui, "compose")
    shot("compose-restored")
    assert path.read_bytes() == changed.encode()
    assert not (path.parent / "novel.json").exists()
    (out / "result.json").write_text(json.dumps({
        "binary_sha256": fingerprint(args.binary.resolve()), "selection": visible,
        "focused_copy": focused, "saved_source": changed,
        "undo_redo": True, "bold_toggle": True, "metadata_created": False,
    }, ensure_ascii=False, indent=2))
print("PASS focused prose selection, edit, bold, undo/redo and source preservation")
