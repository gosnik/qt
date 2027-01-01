#!/usr/bin/env python3
"""Private desktop gate for a reviewed alias change in ordinary Markdown."""
import argparse
import json
from pathlib import Path
import runpy
import subprocess as sp
import time

from qt_novelist import install

parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("binary", type=Path)
parser.add_argument("output", type=Path)
parser.add_argument("cli", type=Path)
parser.add_argument("--calibrate", action="store_true")
parser.add_argument("--stale", action="store_true", help="Check notebook drift before applying")
parser.add_argument("--stale-draft", action="store_true", help="Check a same-length edit during preview")
args = parser.parse_args()
args.output.mkdir(parents=True, exist_ok=True)
editor = runpy.run_path(str(Path(__file__).with_name("measure-editor.py")))
install(editor, args.cli)

with editor["desktop"](args.binary.resolve(), 60) as (ui, display, server, root):
    project = root / "project-first"
    path = project / "article.md"
    raw = '# Water\n\nAstra waits.\n\nA second **Astra**.\n\n`Astra` and [here](Astra).\n'
    path.write_bytes(raw.encode())
    notebook = project / "story/notes.json"
    notebook.parent.mkdir(parents=True, exist_ok=True)
    notebook.write_text(json.dumps({"entities": [{"id": "astra", "kind": "character",
                                                "name": "Astra", "confirmed_aliases": ["Astra", "Mara"]}]}))

    def shot(name):
        time.sleep(.8)
        sp.run(["import", "-display", display, "-window", hex(ui.win),
                args.output / (name + ".png")], check=True)

    def click(x, y):
        ui.click(x, y)
        time.sleep(.5)

    editor["palette"](ui, "article")
    editor["palette"](ui, "compose")
    editor["palette"](ui, "outline")
    shot("outline")
    click(1130, 114)  # Story
    shot("story")
    click(1230, 247)  # Go to profile
    shot("profile")
    click(1100, 382)  # Preview name change
    shot("preview")
    if args.calibrate:
        raise SystemExit(0)
    if args.stale_draft:
        click(350, 265)
        ui.key("Home")
        time.sleep(.2)
        for _ in range(6):
            ui.key("Right")
            time.sleep(.08)
        for _ in range(5):
            ui.key("Right", "Shift_L")
            time.sleep(.08)
        for letter in "rests":
            ui.key(letter)
            time.sleep(.08)
        shot("edited-draft")
        words = sp.check_output(["tesseract", args.output / "edited-draft.png", "stdout",
                                 "--psm", "11"], text=True, stderr=sp.DEVNULL).lower()
        assert "replacements in this draft" not in words, words
        click(1080, 470)  # Attempt the old preview.
        shot("stale-draft")
        ui.key("s", "Control_L")
        time.sleep(1.5)
        changed = raw.replace("Astra waits", "Astra rests")
        assert path.read_bytes() == changed.encode(), path.read_bytes()
        click(1100, 382)
        shot("fresh-draft")
        click(1080, 470)
        ui.key("s", "Control_L")
        time.sleep(1.5)
        expected = changed.replace("Astra rests", "Mara rests").replace("**Astra**", "**Mara**")
        assert path.read_bytes() == expected.encode(), path.read_bytes()
        print("PASS stale draft refused and fresh preview applied")
        raise SystemExit(0)
    if args.stale:
        notebook.write_text(notebook.read_text() + "\n")
        click(1080, 470)
        shot("stale")
        ui.key("s", "Control_L")
        time.sleep(1.5)
        assert path.read_bytes() == raw.encode()
        words = sp.check_output(["tesseract", args.output / "stale.png", "stdout",
                                 "--psm", "11"], text=True, stderr=sp.DEVNULL).lower()
        assert "changed" in words or "stale" in words, words
        print("PASS notebook drift refused")
        raise SystemExit(0)
    click(1055, 438)  # Cancel
    assert path.read_bytes() == raw.encode()
    click(1100, 382)
    click(1080, 470)  # Apply to draft
    shot("applied")
    ui.key("s", "Control_L")
    time.sleep(2)
    expected = raw.replace("Astra waits", "Mara waits").replace("**Astra**", "**Mara**")
    assert path.read_bytes() == expected.encode(), path.read_bytes()
    ui.key("z", "Control_L")
    time.sleep(.4)
    ui.key("s", "Control_L")
    time.sleep(1.5)
    assert path.read_bytes() == raw.encode()
    ui.key("y", "Control_L")
    time.sleep(.4)
    ui.key("s", "Control_L")
    time.sleep(1.5)
    assert path.read_bytes() == expected.encode()
    assert not (project / "novel.json").exists()
    assert not server.streams
    print("PASS alias review, cancel, apply, undo and redo")
