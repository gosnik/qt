#!/usr/bin/env python3
"""Private desktop regression for partial emphasis toggles in Page and Focus."""
import argparse
import os
import sys
from pathlib import Path
import runpy
import subprocess as sp
import time

from qt_novelist import copy
from qt_xvfb import fingerprint

parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("binary", type=Path)
parser.add_argument("output", type=Path)
scenario = parser.add_mutually_exclusive_group()
scenario.add_argument("--soft-lines", action="store_true")
scenario.add_argument("--partial-link", action="store_true")
scenario.add_argument("--mixed-style", action="store_true")
scenario.add_argument("--extend-style", action="store_true")
scenario.add_argument("--nested-style", action="store_true")
args = parser.parse_args()
args.output.mkdir(parents=True, exist_ok=True)
editor = runpy.run_path(str(Path(__file__).with_name("measure-editor.py")))
raw = "**bright harbor**\r\n\r\n**Café tide harbor**\r\n\r\n**[*quiet pier*](target.md)**\r\n"
if args.soft_lines:
    raw = '**Café\r\n海**\r\n\r\nNext\r\n[port](harbor.md "Tide")'
if args.partial_link:
    raw = 'Café [blue sea](harbor.md "Tide") today\r\n'
if args.nested_style:
    raw = 'Before one [**two**](notes.md "Fog") three after\r\n'
elif args.mixed_style or args.extend_style:
    raw = 'Before one **two** three after\r\n'
with editor["desktop"](args.binary.resolve(), 60) as (ui, display, _, root):
    path = root / "project-first/article.md"
    path.write_bytes(raw.encode())
    editor["palette"](ui, "article")
    editor["palette"](ui, "compose")

    def key(k, modifier=None):
        ui.key(k, modifier)
        time.sleep(.14)

    def select(n):
        for _ in range(n):
            key("Right", "Shift_L")

    def copied_selection():
        # Invalidate the previous clipboard owner before every check, so a
        # failed Copy cannot look like the previous successful selection.
        sp.run([sys.executable, "-c",
                "import tkinter as t; r=t.Tk(); r.withdraw(); "
                "r.clipboard_clear(); r.update(); r.destroy()"],
               env=dict(os.environ, DISPLAY=display), check=True, timeout=3)
        return copy(ui, display)

    def save(expected):
        key("s", "Control_L")
        deadline = time.monotonic() + 8
        while path.read_bytes() != expected.encode():
            if time.monotonic() > deadline:
                raise AssertionError(("source differs", path.read_bytes(), expected.encode()))
            time.sleep(.1)

    def shot(name):
        time.sleep(.5)
        sp.run(["import", "-display", display, "-window", hex(ui.win),
                args.output / (name + ".png")], check=True)

    if args.nested_style:
        ui.click(410, 209)
        key("Home", "Control_L")
        for _ in range(8):
            key("Right")
        select(5)
        assert copied_selection() == "ne tw"
        shot("nested-selection")
        ui.click(475, 151)
        changed = 'Before o**ne** [**two**](notes.md "Fog") three after\r\n'
        shot("nested-bold")
        save(changed)
        assert copied_selection() == "ne tw"
        key("z", "Control_L")
        save(raw)
        key("y", "Control_L")
        save(changed)
        key("b", "Control_L")
        second = 'Before one [tw**o**](notes.md "Fog") three after\r\n'
        save(second)
        key("z", "Control_L")
        save(changed)
        key("z", "Control_L")
        save(raw)
        key("Home", "Control_L")
        for _ in range(18):
            key("Right")
        for _ in range(6):
            key("Left", "Shift_L")
        assert copied_selection() == "wo thr"
        ui.click(475, 151)
        reverse = 'Before one [**two**](notes.md "Fog") **thr**ee after\r\n'
        shot("nested-reverse")
        save(reverse)
        assert copied_selection() == "wo thr"
        key("z", "Control_L")
        save(raw)
        key("y", "Control_L")
        save(reverse)
        key("b", "Control_L")
        reverse_second = 'Before one [**t**wo](notes.md "Fog") three after\r\n'
        save(reverse_second)
        key("z", "Control_L")
        save(reverse)
        key("z", "Control_L")
        save(raw)
        assert path.read_bytes() == raw.encode()
        assert not (path.parent / "novel.json").exists()
    elif args.extend_style:
        ui.click(410, 209)
        key("Home", "Control_L")
        for _ in range(8):
            key("Right")
        select(5)
        assert copied_selection() == "ne tw"
        shot("extend-selection")
        ui.click(475, 151)  # Bold toolbar action
        changed = 'Before o**ne two** three after\r\n'
        shot("extend-bold")
        save(changed)
        assert copied_selection() == "ne tw"
        key("z", "Control_L")
        save(raw)
        key("y", "Control_L")
        save(changed)
        key("b", "Control_L")
        removed = 'Before one tw**o** three after\r\n'
        shot("extend-remove")
        save(removed)
        key("z", "Control_L")
        save(changed)
        key("z", "Control_L")
        save(raw)

        key("Home", "Control_L")
        for _ in range(18):
            key("Right")
        for _ in range(6):
            key("Left", "Shift_L")
        assert copied_selection() == "wo thr"
        key("b", "Control_L")
        reverse = 'Before one **two thr**ee after\r\n'
        shot("extend-reverse")
        save(reverse)
        key("z", "Control_L")
        save(raw)
        key("y", "Control_L")
        save(reverse)
        key("b", "Control_L")
        second = 'Before one **t**wo three after\r\n'
        save(second)
        assert copied_selection() == "wo thr"
        key("z", "Control_L")
        save(reverse)
        key("z", "Control_L")
        save(raw)
        key("Home", "Control_L")
        for _ in range(8):
            key("Right")
        select(5)
        key("F10")
        key("a", "Control_L")
        assert copied_selection() == "ne tw"
        key("b", "Control_L")
        shot("extend-focus-boundary")
        save(raw)
        assert copied_selection() == "ne tw"

        key("Escape")
        editor["palette"](ui, "compose")
        key("Home", "Control_L")
        for _ in range(7):
            key("Right")
        select(len("one two three"))
        key("F10")
        key("a", "Control_L")
        assert copied_selection() == "one two three"
        key("Home", "Control_L")
        key("Right")
        select(5)
        assert copied_selection() == "ne tw"
        key("b", "Control_L")
        shot('extend-focus')
        save(changed)
        assert copied_selection() == "ne tw"
        key("z", "Control_L")
        save(raw)
        key("y", "Control_L")
        save(changed)
        key("z", "Control_L")
        save(raw)
        key("Escape")
        assert not (path.parent / "novel.json").exists()
    elif args.mixed_style:
        ui.click(410, 209)
        key("Home", "Control_L")
        for _ in range(8):
            key("Right")
        select(5)
        assert copied_selection() == "ne tw"
        shot("mixed-selection")
        ui.click(495, 151)  # Italic toolbar action
        changed = 'Before o*ne* ***tw*o** three after\r\n'
        shot("mixed-italic")
        save(changed)
        assert copied_selection() == "ne tw"
        key("z", "Control_L")
        save(raw)
        key("y", "Control_L")
        save(changed)
        key("i", "Control_L")
        save(raw)

        key("Home", "Control_L")
        for _ in range(18):
            key("Right")
        for _ in range(6):
            key("Left", "Shift_L")
        assert copied_selection() == "wo thr"
        key("i", "Control_L")
        reverse = 'Before one **t*wo*** *thr*ee after\r\n'
        shot("mixed-reverse-italic")
        save(reverse)
        assert copied_selection() == "wo thr"
        key("z", "Control_L")
        save(raw)
        key("y", "Control_L")
        save(reverse)
        assert path.read_bytes() == reverse.encode()
        key("i", "Control_L")
        save(raw)

        # Restoring a letter inside a styled word must rejoin both sides.
        key("Home", "Control_L")
        for _ in range(12):
            key("Right")
        select(1)
        assert copied_selection() == "w"
        key("b", "Control_L")
        save("Before one **t**w**o** three after\r\n")
        assert copied_selection() == "w"
        key("b", "Control_L")
        save(raw)
        assert copied_selection() == "w"
        shot("mixed-rejoined")
        assert not (path.parent / "novel.json").exists()
    elif args.partial_link:
        def count(name, expected, focus=False):
            crop = "440x55+0+50" if focus else "59x28+264+804"
            image = sp.check_output([
                "convert", args.output / (name + ".png"), "-crop", crop,
                "-resize", "300%" if focus else "500%", "-colorspace", "gray",
                "-contrast-stretch", "1%x1%", "-negate", "-bordercolor", "white", "-border", "10", "png:-",
            ])
            options = ["--psm", "7"] if focus else ["--psm", "7", "-c", "tessedit_char_whitelist=0123456789words"]
            result = sp.check_output(["tesseract", "stdin", "stdout", *options],
                                     input=image, stderr=sp.DEVNULL).decode().strip()
            if focus:
                assert f"selectedpassage{expected}words" in "".join(
                    c for c in result.lower() if c.isalnum()), (name, result)
            else:
                assert result.replace(" ", "") == f"{expected}words", (name, result)

        selected = "Café blue"
        bold = '**Café** [**blue** sea](harbor.md "Tide") today\r\n'
        italic = 'Café [blue *sea*](harbor.md "Tide") *today*\r\n'
        ui.click(410, 209)
        key("Home", "Control_L")
        select(len(selected))
        assert copied_selection() == selected
        shot("compose-selection")
        ui.click(475, 151)  # Bold toolbar action
        shot("compose-bold")
        save(bold)
        assert copied_selection() == selected
        key("z", "Control_L")
        save(raw)
        key("y", "Control_L")
        save(bold)
        key("b", "Control_L")
        save(raw)
        assert copied_selection() == selected

        key("Home", "Control_L")
        for _ in "Café blue ":
            key("Right")
        select(len("sea today"))
        assert copied_selection() == "sea today"
        key("F10")
        key("a", "Control_L")
        assert copied_selection() == "sea today"
        shot("focus-selection")
        key("i", "Control_L")
        shot("focus-italic")
        save(italic)
        assert copied_selection() == "sea today"
        key("z", "Control_L")
        save(raw)
        key("y", "Control_L")
        save(italic)
        assert copied_selection() == "sea today"
        key("z", "Control_L")
        save(raw)
        key("Escape")
        assert path.read_bytes() == raw.encode()
        editor["palette"](ui, "compose")
        ui.click(560, 151)  # Markdown source mode
        shot("markdown-count")
        ui.click(300, 151)
        shot("page-count")
        for name in ("compose-selection", "compose-bold", "page-count"):
            count(name, 4)
        count("markdown-count", 5)
        for name in ("focus-selection", "focus-italic"):
            count(name, 2, focus=True)
        assert path.read_bytes() == raw.encode()
        assert not (path.parent / "novel.json").exists()
    elif args.soft_lines:
        selected = "Café\n海"
        changed = raw.replace("**", "***")

        def select_prose():
            key("Home", "Control_L")
            select(len(selected))
            actual = copied_selection()
            assert actual == selected, ("selection", actual, selected)

        ui.click(410, 209)
        select_prose()
        shot("compose-selection")
        ui.click(495, 151)  # Italic toolbar action
        shot("compose-italic")
        save(changed)
        assert copied_selection() == selected
        key("z", "Control_L")
        save(raw)
        key("y", "Control_L")
        save(changed)
        key("z", "Control_L")
        save(raw)

        select_prose()
        key("F10")
        # Focus opens the selected passage with a collapsed insertion point.
        key("a", "Control_L")
        assert copied_selection() == selected
        shot("focus-selection")
        key("i", "Control_L")
        shot("focus-italic")
        save(changed)
        assert copied_selection() == selected
        key("z", "Control_L")
        save(raw)
        key("y", "Control_L")
        save(changed)
        key("z", "Control_L")
        save(raw)
        key("Escape")
        assert path.read_bytes() == raw.encode()
        editor["palette"](ui, "compose")
        key("a", "Control_L")
        full = selected + "\n\nNext\nport"
        assert copied_selection() == full
        key("b", "Control_L")
        shot("separate-paragraphs")
        save(raw)
        assert copied_selection() == full
        key("End", "Control_L")
        for _ in "Next\nport":
            key("Left", "Shift_L")
        assert copied_selection() == "Next\nport"
        key("b", "Control_L")
        shot("linked-ending")
        save(raw.replace("Next", "**Next") + "**")
        assert copied_selection() == "Next\nport"
        key("z", "Control_L")
        save(raw)
        assert not (path.parent / "novel.json").exists()
    else:
        ui.click(410, 209)
        key("Home", "Control_L")
        select(6)
        assert copied_selection() == "bright"
        shot("page-selection")
        key("b", "Control_L")
        shot("page-toggle")
        changed = raw.replace("**bright harbor**", "bright **harbor**", 1)
        save(changed)
        assert copied_selection() == "bright"
        key("z", "Control_L")
        save(raw)

        # Focus contains the complete original mark. Toggle only its middle.
        key("Home", "Control_L")
        key("Down")
        key("Down")
        key("Home")
        select(len("Café tide harbor"))
        assert copied_selection() == "Café tide harbor"
        key("F10")
        # Focus opens the selected passage with a collapsed insertion point.
        key("a", "Control_L")
        assert copied_selection() == "Café tide harbor"
        key("Home", "Control_L")
        for _ in "Café ":
            key("Right")
        select(4)
        assert copied_selection() == "tide"
        shot("focus-selection")
        key("b", "Control_L")
        focused = raw.replace("**Café tide harbor**", "**Café** tide **harbor**", 1)
        shot("focus-toggle")
        save(focused)
        assert copied_selection() == "tide"
        key("z", "Control_L")
        save(raw)
        key("y", "Control_L")
        save(focused)
        key("z", "Control_L")
        save(raw)
        key("Escape")
        assert path.read_bytes() == raw.encode()
        editor["palette"](ui, "compose")
        key("Home", "Control_L")
        for _ in range(4):
            key("Down")
        key("Home")
        select(len("quiet"))
        assert copied_selection() == "quiet"
        ui.click(495, 151)  # Italic, through the toolbar rather than a shortcut
        time.sleep(.4)
        shot("link-italic")
        italic = raw.replace("[*quiet pier*]", "[quiet *pier*]", 1)
        save(italic)
        assert copied_selection() == "quiet"
        key("x")
        typed = italic.replace("[quiet *pier*]", "[x *pier*]", 1)
        save(typed)
        shot("link-typed")
        key("z", "Control_L")
        save(italic)
        key("z", "Control_L")
        save(raw)
        assert not (path.parent / "novel.json").exists()
case = "soft lines, paragraph boundary, link" if args.soft_lines else "partial emphasis"
if args.partial_link:
    case = "partial link, exact title and destination, second toggle, visible and source counts"
if args.nested_style:
    case = "Compose partial link, exact destination and title, reverse selection"
elif args.extend_style:
    case = "Extend emphasis, Compose and Focus, reverse keyboard selection"
elif args.mixed_style:
    case = "Compose mixed emphasis, toolbar and reverse keyboard selection"
else:
    case += ", Focus"
print(f"PASS {case}, retained selection, CRLF and undo/redo", fingerprint(args.binary))
