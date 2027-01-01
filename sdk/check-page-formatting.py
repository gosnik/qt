"""Check the writer's block controls against source bytes on a private display."""
import argparse
import csv
import io
import os
from pathlib import Path
import runpy
import subprocess
import sys
import time

editor = runpy.run_path(str(Path(__file__).with_name("measure-editor.py")))
parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("binary", type=Path)
parser.add_argument("output", type=Path)
parser.add_argument("--paragraphs", action="store_true", help="Exercise multi-paragraph quotation")
args = parser.parse_args()
args.output.mkdir(parents=True, exist_ok=True)

with editor["desktop"](args.binary.resolve(), 60) as (ui, display, _, root):
    path = root / "project-first/article.md"
    raw = "Café **tide**\r\n" + ("\r\n" if args.paragraphs else "") + "Blue sea"
    path.write_bytes(raw.encode())
    editor["palette"](ui, "article")
    editor["palette"](ui, "compose")

    def capture(name):
        time.sleep(.5)
        subprocess.run(["import", "-display", display, "-window", hex(ui.win),
                        args.output / f"{name}.png"], check=True)

    def ctrl(key):
        ui.key(key, "Control_L")
        time.sleep(.35)

    def save(expected):
        ctrl("s")
        deadline = time.monotonic() + 5
        while path.read_bytes() != expected.encode():
            if time.monotonic() > deadline:
                capture("unexpected")
                raise AssertionError((expected.encode(), path.read_bytes()))
            time.sleep(.1)

    def selected():
        from qt_xvfb import X, XT
        control = X.XKeysymToKeycode(ui.d, X.XStringToKeysym(b"Control_L"))
        XT.XTestFakeKeyEvent(ui.d, control, 1, 0)
        X.XFlush(ui.d)
        time.sleep(.14)
        ui.key("c")
        time.sleep(.2)
        XT.XTestFakeKeyEvent(ui.d, control, 0, 0)
        X.XFlush(ui.d)
        time.sleep(.2)
        return subprocess.check_output([sys.executable, "-c",
            "import tkinter as t,sys; r=t.Tk(); r.withdraw(); "
            "sys.stdout.buffer.write(r.clipboard_get().encode())"],
            env=dict(os.environ, DISPLAY=display)).decode()

    def toolbar():
        # Read once before hover/focus outlines obscure the rendered label.
        crop = subprocess.check_output([
            "convert", args.output / "before.png", "-crop", "740x33+265+135",
            "-resize", "300%", "-colorspace", "gray", "-contrast-stretch",
            "1%x1%", "-negate", "png:-",
        ])
        data = subprocess.check_output(
            ["tesseract", "stdin", "stdout", "--psm", "7", "tsv"],
            input=crop, stderr=subprocess.DEVNULL).decode()
        return {
            row["text"]: (265 + (int(row["left"]) + int(row["width"]) // 2) // 3, 151)
            for row in csv.DictReader(io.StringIO(data), delimiter="\t")
        }

    def counts(*shots):
        for shot in shots:
            crop = subprocess.check_output([
                "convert", args.output / f"{shot}.png", "-crop", "88x32+265+805",
                "-resize", "300%", "-colorspace", "gray", "-contrast-stretch",
                "1%x1%", "-negate", "png:-",
            ])
            count = subprocess.check_output(
                ["tesseract", "stdin", "stdout", "--psm", "7"],
                input=crop, stderr=subprocess.DEVNULL,
            ).decode().replace(" ", "").lower()
            assert count.startswith("4words"), (shot, count)

    def focus_count(shot):
        ui.key("F10")
        capture(shot)
        header = subprocess.check_output(["convert", args.output / f"{shot}.png",
                                           "-crop", "480x75+0+45", "-resize", "300%", "png:-"])
        words = subprocess.check_output(["tesseract", "stdin", "stdout", "--psm", "6"],
                                        input=header, stderr=subprocess.DEVNULL).decode()
        assert "selectedpassage4words" in "".join(c for c in words.lower() if c.isalnum()), words

    ui.click(410, 209)
    ctrl("a")
    capture("before")
    buttons = toolbar()
    if args.paragraphs:
        ui.click(*buttons["Bullets"])
        capture("bullets-refused")
        save(raw)
        assert selected() == "Café tide\n\nBlue sea"
        ui.click(*buttons["Quote"])
        capture("quote")
        # The fixture has four words. Quotation bars and the blank
        # separator must not inflate the writer's progress.
        counts("before", "quote")
        changed = "> Café **tide**\r\n>\r\n> Blue sea"
        save(changed)
        assert selected() == "Café tide\n│\n│ Blue sea"
        ctrl("z")
        save(raw)
        assert selected() == "Café tide\n\nBlue sea"
        ctrl("y")
        save(changed)
        assert selected() == "Café tide\n│\n│ Blue sea"
        focus_count("focus-quote")
        ui.key("a", "Control_L")
        time.sleep(.3)
        assert selected() == "Café tide\n│\n│ Blue sea"
        assert path.read_bytes() == changed.encode()
        ui.key("Escape")
        time.sleep(.6)
        assert path.read_bytes() == changed.encode()
        assert selected() == "Café tide\n│\n│ Blue sea"
        ui.click(*buttons["Quote"])
        time.sleep(.35)
        save(raw)
        assert selected() == "Café tide\n\nBlue sea"
        assert not (path.parent / "novel.json").exists()
        print("PASS multi-paragraph quote, bullet refusal, selection, CRLF, undo/redo and toggle")
        raise SystemExit(0)
    for label, marker, glyph in [("Bullets", "- ", "• "), ("Quote", "> ", "│ "),
                                 ("Numbers", "1. ", "1. ")]:
        ui.click(*buttons[label])
        capture(label)
        changed = marker + raw.replace("\r\n", "\r\n" + marker)
        if label == "Numbers":
            changed = "1. Café **tide**\r\n2. Blue sea"
        save(changed)
        copied = selected()
        expected = "Café tide\n2. Blue sea" if label == "Numbers" else "Café tide\n" + glyph + "Blue sea"
        assert copied == expected, repr(copied)
        if label == "Numbers":
            counts("before", label)
            focus_count("focus-numbers")
            ui.key("Escape")
            time.sleep(.6)
            assert selected() == expected
        ctrl("z")
        save(raw)
        ctrl("y")
        save(changed)
        ui.click(*buttons[label])
        time.sleep(.35)
        save(raw)
        assert selected() == "Café tide\nBlue sea"
    assert not (path.parent / "novel.json").exists()
    print("PASS Bullets, Quote and Numbers, selection, CRLF, inline emphasis, Save, Undo and Redo")
