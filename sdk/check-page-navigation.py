#!/usr/bin/env python3
"""Isolated Page footnote and table navigation gate."""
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
p.add_argument("--styled", action="store_true", help="Edit an aligned table with emphasis, a strong header and a link")
p.add_argument("--blank", action="store_true", help="Navigate through an empty cell before typing")
p.add_argument("--repeated", action="store_true", help="Check repeated footnote origins and explicit references")
p.add_argument("--long", action="store_true", help="Insert a 500 KiB Breakwater manuscript between references and definition")
p.add_argument("--add-row", action="store_true", help="Add a table row from the final cell and edit its first cell")
p.add_argument("--quick-tab", action="store_true", help="Send Shift+Tab press and release without a pause")
args = p.parse_args()
if sum((args.styled, args.blank, args.repeated, args.add_row)) > 1:
    p.error("Choose one of --styled, --blank, --repeated or --add-row")
if args.long and not args.repeated:
    p.error("--long requires --repeated")
args.output.mkdir(parents=True, exist_ok=True)
editor = runpy.run_path(str(Path(__file__).with_name("measure-editor.py")))
raw = "Wind[^1] at sea.\n\n[^1]: North wind.\n\n| Place | Weather |\n| :--- | ---: |\n| Pier | Calm |\n"
if args.add_row:
    raw = raw.replace("\n", "\r\n") + "\r\nTail café.\r\n"
if args.styled:
    raw = raw.replace("| Place | Weather |", "| **Place** | **Weather** |")
    raw = raw.replace("| Pier | Calm |", "| *Pier* | [Calm](notes.md) |\n| Île de Ré | **High winds** |\n| North harbour | *Rain* |")
    raw = raw.replace("\n", "\r\n")
if args.blank:
    raw = raw.replace("| Pier | Calm |", "| Pier |  |\n| Reef | **Calm** |").replace("\n","\r\n")
if args.repeated:
    raw = "海 Wind[^x] at sea.\r\n\r\nAgain[^X] at dusk.\r\n\r\n[^x]: North wind 🌊.\r\n"
if args.long:
    prose = Path("crates/qt-novel/tests/fixtures/outline-breakwater.md").read_text().strip()
    prose = prose.replace("\n", "\r\n")
    chapters = "".join(f"## Breakwater passage {i:04}\r\n\r\n{prose}\r\n\r\n"
                       for i in range(850))
    raw = raw.replace("[^x]: North wind", chapters + "[^x]: North wind")
    assert len(raw.encode()) >= 500 * 1024
with editor["desktop"](args.binary.resolve(), 60) as (ui, display, _, root):
    path = root / "project-first/article.md"
    path.write_bytes(raw.encode())
    editor["palette"](ui, "article")
    editor["palette"](ui, "compose")

    def key(k, modifier=None):
        if modifier and not (args.quick_tab and k == "Tab"):
            code = X.XKeysymToKeycode(ui.d, X.XStringToKeysym(modifier.encode()))
            XT.XTestFakeKeyEvent(ui.d, code, 1, 0)
            X.XFlush(ui.d)
            time.sleep(.12)
            ui.key(k)
            time.sleep(.23)
            XT.XTestFakeKeyEvent(ui.d, code, 0, 0)
            X.XFlush(ui.d)
        else:
            ui.key(k, modifier)
        time.sleep(.2)

    def shot(name):
        time.sleep(.5)
        sp.run(["import", "-display", display, "-window", hex(ui.win),
                args.output / (name + ".png")], check=True)

    def press_label(label):
        time.sleep(.5)
        image = args.output / "controls.png"
        sp.run(["import", "-display", display, "-window", hex(ui.win), image], check=True)
        data = sp.check_output(["tesseract", image, "stdout", "--psm", "11", "tsv"],
                               text=True, stderr=sp.DEVNULL)
        words = [r for r in csv.DictReader(io.StringIO(data), delimiter="\t")
                 if r["text"].strip() and 260 < int(r["left"]) < 1000]
        norm = lambda s: "".join(c for c in s.lower() if c.isalnum())
        tokens = [norm(word) for word in label.split()]
        for i in range(len(words) - len(tokens) + 1):
            actual = [norm(r["text"]) for r in words[i:i+len(tokens)]]
            if actual[:-1] == tokens[:-1] and actual[-1].startswith(tokens[-1]):
                r = words[i]
                ui.click(int(r["left"]) + int(r["width"]) // 2,
                         int(r["top"]) + int(r["height"]) // 2)
                time.sleep(.4)
                return
        raise AssertionError(f"Missing {label} in {image}")

    def copy():
        key("c", "Control_L")
        time.sleep(.3)
        return sp.check_output([sys.executable, "-c",
            "import tkinter as t,sys; r=t.Tk(); r.withdraw(); "
            "sys.stdout.buffer.write(r.clipboard_get().encode())"],
            env=dict(os.environ, DISPLAY=display), timeout=60 if args.long else 3).decode()

    def expect(text):
        deadline = time.monotonic() + (90 if args.long else 6)
        while path.read_bytes() != text.encode():
            if time.monotonic() > deadline:
                raise AssertionError(f"Unexpected Markdown bytes: {path.read_bytes()[:250]!r}")
            time.sleep(.1)

    if args.repeated:
        def visible(name, phrase):
            if not args.long:
                shot(name)
                return
            start = time.monotonic()
            deadline = start + 90
            while time.monotonic() < deadline:
                shot(name)
                image = args.output / (name + ".png")
                text = sp.check_output(["tesseract", image, "stdout", "--psm", "11"],
                                       text=True, stderr=sp.DEVNULL)
                if phrase.lower() in " ".join(text.lower().split()):
                    print(f"{name}: visible {phrase!r} after {time.monotonic()-start:.1f}s", flush=True)
                    return
            raise AssertionError(f"{phrase!r} did not scroll into view: {image}")

        ui.click(400, 230)
        time.sleep(.4)
        key("Home", "Control_L")
        # Page projection omits the caret in each resolved footnote marker
        # and normalizes CRLF to one visible newline.
        if args.long:
            key("Down")
            key("Down")
            for _ in range(len("Again[")):
                key("Right")
        else:
            for _ in range(len("海 Wind[x] at sea.\n\nAgain[")):
                key("Right")
        started = time.monotonic()
        key("Return", "Control_L")
        visible("repeated-body", "North wind")
        assert copy() == "North wind 🌊."
        if args.long:
            print(f"forward jump: {time.monotonic()-started:.1f}s including copy", flush=True)
        started = time.monotonic()
        key("Return", "Control_L")
        visible("repeated-return", "Again")
        assert copy() == "X"
        if args.long:
            print(f"return jump: {time.monotonic()-started:.1f}s including copy", flush=True)
        key("Return", "Control_L")
        if args.long:
            visible("repeated-body-again", "North wind")
        assert copy() == "North wind 🌊."
        key("Right")
        key("1", "Shift_L")
        changed = raw.replace("North wind 🌊.", "North wind 🌊.!")
        key("s", "Control_L")
        expect(changed)
        # An edit invalidates the remembered origin. Stay at the definition
        # and choose a reference explicitly.
        key("Left")
        key("Return", "Control_L")
        shot("repeated-no-origin")
        shot("repeated-references")
        press_label("Reference 2")
        shot("repeated-chosen-reference")
        assert copy() == "X"
        key("z", "Control_L")
        key("s", "Control_L")
        expect(raw)
        key("y", "Control_L")
        key("s", "Control_L")
        expect(changed)
        assert not (path.parent / "novel.json").exists()
        print("PASS repeated footnotes, explicit references, CRLF Unicode and undo/redo")
        sys.exit(0)

    ui.click(400, 230)
    time.sleep(.4)
    key("Home", "Control_L")
    for _ in range(5):
        key("Right")
    key("Return", "Control_L")
    shot("note-body")
    assert copy() == "North wind."
    key("Return", "Control_L")
    shot("note-return")
    assert copy() == "1"
    # Locate the cell by clicking the rendered table.
    if args.styled:
        shot("styled-table")
    ui.click(325, 366)
    time.sleep(.4)
    key("Tab")
    if args.add_row:
        # Tab from the final authored cell creates a new row and selects its
        # first blank cell. Keep the following prose outside the table.
        key("Tab")
        shot("table-add-row")
        added = raw.replace("| Pier | Calm |", "| Pier | Calm |\r\n|  |  |")
        key("s", "Control_L")
        expect(added)
        key("x", "Shift_L")
        changed = added.replace("|  |  |", "| X |  |")
        key("s", "Control_L")
        expect(changed)
        key("z", "Control_L")
        key("s", "Control_L")
        expect(added)
        key("z", "Control_L")
        key("s", "Control_L")
        expect(raw)
        key("y", "Control_L")
        key("s", "Control_L")
        expect(added)
        key("y", "Control_L")
        key("s", "Control_L")
        expect(changed)
        shot("table-add-row-edited")
        # Click the visible action, allowing OCR to join its two words.
        data = sp.check_output(["tesseract", args.output / "table-add-row-edited.png",
                                "stdout", "--psm", "11", "tsv"], text=True, stderr=sp.DEVNULL)
        buttons = [r for r in csv.DictReader(io.StringIO(data), delimiter="\t")
                   if r["text"].lower() in ("add", "addrow") and 260 < int(r["left"]) < 930
                   and int(r["top"]) < 200]
        assert len(buttons) == 1, buttons
        button = buttons[0]
        ui.click(int(button["left"]) + int(button["width"]) // 2,
                 int(button["top"]) + int(button["height"]) // 2)
        time.sleep(.4)
        key("s", "Control_L")
        expect(changed.replace("| X |  |", "| X |  |\r\n|  |  |"))
        key("z", "Control_L")
        key("s", "Control_L")
        expect(changed)
        # The final Undo restores column one. Type immediately after
        # moving to column two, then after creating another row.
        for character, updated in (
            ("y", "| X | y |"),
            ("z", "| X | y |\r\n| z |  |"),
        ):
            ui.key("Tab")
            ui.key(character)
            time.sleep(.35)
            key("s", "Control_L")
            expect(changed.replace("| X |  |", updated))
        shot("table-rapid-input")
        assert not (path.parent / "novel.json").exists()
        print("PASS rapid typing, table Tab and toolbar row insertion, CRLF prose boundary and undo/redo")
        sys.exit(0)
    shot("table-next")
    if args.blank:
        key("Tab")
        assert copy() == "Reef"
        key("Tab", "Shift_L")
        shot("table-back-to-blank")
    else:
        assert copy() == "Calm"
    if args.styled:
        key("Tab")
        assert copy() == "Île de Ré"
        key("Tab", "Shift_L")
        assert copy() == "Calm"
    if not args.blank:
        # A raw pipe would split this row into an extra column. The editor
        # must leave both the authored source and the selected cell intact.
        key("backslash", "Shift_L")
        key("s", "Control_L")
        expect(raw)
        assert copy() == "Calm"
        shot("table-guard")
    key("Tab", "Shift_L")
    shot("table-previous")
    assert copy() == "Pier"
    key("Tab")
    if not args.blank:
        assert copy() == "Calm"
    key("x", "Shift_L")
    changed = raw.replace("|  |", "| X |") if args.blank else raw.replace("Calm", "X")
    key("s", "Control_L")
    expect(changed)
    key("z", "Control_L")
    key("s", "Control_L")
    expect(raw)
    key("y", "Control_L")
    key("s", "Control_L")
    expect(changed)
    press_label("Markdown")
    shot("markdown")
    ui.click(400, 230)
    time.sleep(.4)
    key("a", "Control_L")
    assert copy().replace("\r\n", "\n") == changed.replace("\r\n", "\n")
    assert not (path.parent / "novel.json").exists()
    print("PASS note navigation, table navigation, edit history and Markdown")
