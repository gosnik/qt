#!/usr/bin/env python3
"""Authoring smoke test for the 1320x880 Linux Xvfb fixture."""
import argparse
from pathlib import Path
import runpy
import subprocess
import time

from qt_xvfb import MARKDOWN_BUTTON

editor = runpy.run_path(str(Path(__file__).with_name("measure-editor.py")))
args = argparse.ArgumentParser(description=__doc__)
args.add_argument("binary", type=Path)
args.add_argument("output", type=Path)
options = args.parse_args()
options.output.mkdir(parents=True, exist_ok=True)

original = Path("crates/qt-novel/tests/fixtures/outline-breakwater.md").read_text()
original = original.replace("halfway", "**halfway**").replace("shutter", "*shutter*")
with editor["desktop"](options.binary.resolve(), 60) as (ui, display, _, root):
    path = root / "project-first/article.md"
    path.write_text(original)
    editor["palette"](ui, "article")
    editor["palette"](ui, "compose")

    def capture(name):
        time.sleep(.55)
        subprocess.run(["import", "-display", display, "-window", hex(ui.win),
                        options.output / f"{name}.png"], check=True)

    def press(key, modifier=None):
        ui.key(key, modifier)
        time.sleep(.18)

    def click(x, y):
        ui.click(x, y)
        time.sleep(.35)

    def saved(expected, autosave=False):
        if not autosave:
            press("s", "Control_L")
        deadline = time.monotonic() + 6
        while path.read_bytes() != expected.encode():
            if time.monotonic() > deadline:
                raise RuntimeError(f"Unexpected saved bytes after {expected[:65]!r}")
            time.sleep(.1)

    capture("page")
    press("Home", "Control_L")
    press("Down")
    press("Down")
    for _ in "Astra":
        press("Right", "Shift_L")
    click(471, 152)  # Bold
    bold = original.replace("Astra was", "**Astra** was")
    saved(bold)
    press("z", "Control_L")
    saved(original)
    press("y", "Control_L")
    saved(bold)
    press("i", "Control_L")
    both = original.replace("Astra was", "***Astra*** was")
    saved(both)
    click(*MARKDOWN_BUTTON)
    capture("source")
    click(299, 152)  # Show page
    saved(both)
    press("Home", "Control_L")
    click(424, 151)
    saved("#" + both)
    click(300, 151)
    saved(both[2:])
    click(369, 150)
    saved(both)
    press("End")
    press("space")
    press("a")
    saved(both.replace("crossing", "crossing a"), autosave=True)
    assert not (path.parent / "novel.json").exists()
    print("Page, source, selection, formatting, undo, redo and autosave passed")

# A separate scratch document exercises a nested link through the page projection.
nested = "start [**bright** dawn](path.md) end\n\n" + original
with editor["desktop"](options.binary.resolve(), 60) as (ui, display, _, root):
    path = root / "project-first/article.md"
    path.write_bytes(nested.encode())
    editor["palette"](ui, "article")
    editor["palette"](ui, "compose")

    def key(k, mod=None):
        ui.key(k, mod)
        time.sleep(.18)

    def expect(source):
        deadline = time.monotonic() + 6
        while path.read_bytes() != source.encode():
            if time.monotonic() > deadline:
                raise RuntimeError("Nested link source did not match expected bytes")
            time.sleep(.1)

    key("Home", "Control_L")
    # The rendered text is 'start bright dawn end'. Insert inside bold link text.
    for _ in range(8):
        key("Right")
    key("x")
    changed = nested.replace("bright", "brxight", 1)
    key("s", "Control_L")
    expect(changed)
    key("z", "Control_L")
    key("s", "Control_L")
    expect(nested)
    key("y", "Control_L")
    key("s", "Control_L")
    expect(changed)
    # The Markdown view must expose the same exact source as the saved file.
    ui.click(*MARKDOWN_BUTTON)
    time.sleep(.5)
    subprocess.run(["import", "-display", display, "-window", hex(ui.win),
                    options.output / "nested-source.png"], check=True)
    assert path.read_bytes() == changed.encode()
    assert not (path.parent / "novel.json").exists()
    print("Nested link edit, undo, redo and exact saved bytes passed")

# Lists and quotations retain their Markdown markers when editing projected text.
raw = "- First\n  + Nested\n    * Deep\n      1) **Ordered**\n         + Child\n+ Second\n\n> Said Ada.\n\n```text\n- raw\n```\n"
with editor["desktop"](options.binary.resolve(), 60) as (ui, display, _, root):
    import os
    import sys
    path = root / "project-first/article.md"
    path.write_bytes(raw.encode())
    editor["palette"](ui, "article")
    editor["palette"](ui, "compose")

    def key(k, mod=None):
        ui.key(k, mod)
        time.sleep(.18)

    def copy():
        from qt_xvfb import X, XT
        def chord(k):
            code = X.XKeysymToKeycode(ui.d, X.XStringToKeysym(b"Control_L"))
            XT.XTestFakeKeyEvent(ui.d, code, 1, 0)
            X.XFlush(ui.d)
            time.sleep(.12)
            ui.key(k)
            time.sleep(.23)
            XT.XTestFakeKeyEvent(ui.d, code, 0, 0)
            X.XFlush(ui.d)
            time.sleep(.25)
        chord("a")
        chord("c")
        return subprocess.check_output([sys.executable, "-c",
            "import tkinter as t,sys; r=t.Tk(); r.withdraw(); "
            "sys.stdout.buffer.write(r.clipboard_get().encode())"],
            env=dict(os.environ, DISPLAY=display))

    def shot(name):
        time.sleep(.5)
        subprocess.run(["import", "-display", display, "-window", hex(ui.win),
                        options.output / f"blocks-{name}.png"], check=True)

    def expect(text):
        deadline = time.monotonic() + 6
        while path.read_bytes() != text.encode():
            if time.monotonic() > deadline:
                raise RuntimeError("Block source bytes differ")
            time.sleep(.1)

    ui.click(400, 230)
    time.sleep(.4)
    shot("page-before-copy")
    page = copy()
    assert "• First\n  • Nested\n    • Deep\n      1) Ordered\n         • Child\n• Second" in page.decode() and "│ Said Ada." in page.decode(), repr(page)
    assert "- raw" in page.decode(), repr(page)
    shot("page")
    key("Home", "Control_L")
    key("Down")
    key("Home")
    for _ in range(5):
        key("Right")
    key("x")
    changed = raw.replace("Nested", "Nxested")
    key("s", "Control_L")
    expect(changed)
    key("z", "Control_L")
    key("s", "Control_L")
    expect(raw)
    key("y", "Control_L")
    key("s", "Control_L")
    expect(changed)
    ui.click(*MARKDOWN_BUTTON)
    time.sleep(.5)
    shot("markdown")
    ui.click(400, 230)
    time.sleep(.4)
    assert copy() == changed.encode(), "Markdown copy differs"
    assert path.read_bytes() == changed.encode()
    assert not (path.parent / "novel.json").exists()
    print("List/quote projections, fenced literal, edit/undo/redo and Markdown bytes passed")

# Repeated visible characters must retain their distinct formatting boundaries.
repeated = "**aa**a\n"
with editor["desktop"](options.binary.resolve(), 60) as (ui, display, _, root):
    path = root / "project-first/article.md"
    path.write_bytes(repeated.encode())
    editor["palette"](ui, "article")
    editor["palette"](ui, "compose")

    def key(k, mod=None):
        ui.key(k, mod)
        time.sleep(.18)

    def expect(source):
        key("s", "Control_L")
        deadline = time.monotonic() + 6
        while path.read_bytes() != source.encode():
            if time.monotonic() > deadline:
                raise RuntimeError(f"Repeated character bytes differ: {path.read_bytes()!r}")
            time.sleep(.1)

    key("Home", "Control_L")
    key("Right")
    ui.key("a")
    ui.key("Right")
    expect("**aaa**a\n")
    key("z", "Control_L")
    expect(repeated)
    key("Home", "Control_L")
    key("Right")
    key("Right")
    ui.key("a")
    ui.key("Right")
    expect("**aa**aa\n")
    assert not (path.parent / "novel.json").exists()
    print("Repeated character insertion inside and after bold, undo and exact bytes passed")
