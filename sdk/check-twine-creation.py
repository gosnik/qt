#!/usr/bin/env python3
"""Create a new Twine story alongside an existing story in a disposable project."""
import argparse
import json
from pathlib import Path
import re
import runpy
import subprocess as sp
import time
import uuid

from qt_novelist import install
from qt_xvfb import X, XT

p = argparse.ArgumentParser(description=__doc__)
for key in ["binary", "output", "cli"]:
    p.add_argument(key, type=Path)
p.add_argument("--format", choices=["SugarCube", "Harlowe"], default="SugarCube")
p.add_argument("--calibrate", action="store_true")
args = p.parse_args()
args.output.mkdir(parents=True, exist_ok=True)
editor = runpy.run_path(str(Path(__file__).with_name("measure-editor.py")))
install(editor, args.cli)
scope = editor["desktop"].__wrapped__.__globals__
base = scope["fixture"]
original = Path("crates/qt-novel/tests/fixtures/harlowe-roundtrip.twee").read_bytes()
draft = b"# Sea glass\n\nLeave this draft alone.\n"


def fixture(root, port, _):
    home = base(root, port, draft)
    (root / "project-first/bracken.twee").write_bytes(original)
    return home


scope["fixture"] = fixture
with editor["desktop"](args.binary.resolve(), 60) as (ui, display, server, root):
    folder = root / "project-first"

    def shot(label):
        time.sleep(.65)
        image = args.output / (label + ".png")
        sp.run(["import", "-display", display, "-window", hex(ui.win), image], check=True)
        text = sp.check_output(["tesseract", image, "stdout", "--psm", "11"],
                               text=True, stderr=sp.DEVNULL)
        (args.output / (label + ".txt")).write_text(text)
        return " ".join(text.lower().split())

    def click(x, y):
        ui.click(x, y)
        time.sleep(.45)

    def fill(x, y, value):
        click(x, y)
        ctrl = X.XKeysymToKeycode(ui.d, X.XStringToKeysym(b"Control_L"))
        XT.XTestFakeKeyEvent(ui.d, ctrl, 1, 0)
        X.XFlush(ui.d)
        time.sleep(.15)
        ui.key("a")
        time.sleep(.15)
        XT.XTestFakeKeyEvent(ui.d, ctrl, 0, 0)
        X.XFlush(ui.d)
        time.sleep(.15)
        for char in value:
            ui.key({" ": "space", ".": "period"}.get(char, char))
            time.sleep(.07)

    def unchanged():
        assert (folder / "article.md").read_bytes() == draft
        assert (folder / "bracken.twee").read_bytes() == original
        assert not (folder / "novel.json").exists()
        assert not server.streams

    def verify():
        data = (folder / "dusk.twee").read_text()
        assert ":: StoryTitle\nharbour lights\n" in data
        metadata = json.loads(data.split(":: StoryData\n", 1)[1].split("\n\n::", 1)[0])
        assert uuid.UUID(metadata["ifid"]).version == 4
        assert metadata["format"] == args.format
        assert metadata["format-version"] == {"SugarCube":"2.37.3", "Harlowe":"3.3.9"}[args.format]
        assert metadata["start"] == "Start"
        assert len(re.findall(r"^:: Start(?: |$)", data, flags=re.M)) == 1
        unchanged()

    editor["palette"](ui, "article")
    editor["palette"](ui, "compose")
    editor["palette"](ui, "harlowe")
    chooser = shot("chooser")
    assert "bracken.twee" in chooser and "branching story" in chooser, chooser
    unchanged()
    click(439, 158)
    info = shot("inspect")
    assert "bracken pier" in info and "harlowe" in info and "3.3.9" in info, info
    unchanged()
    click(333, 375)
    form = shot("new")
    assert "story title" in form and "new twee file" in form, form
    fill(351, 430, "dusk.twee")
    fill(351, 480, "harbour lights")
    click(391, 535)
    if args.calibrate:
        shot("formats")
    click(338, 598 if args.format == "SugarCube" else 566)
    selected = shot("selected")
    assert args.format.lower() in selected and "harbour lights" in selected, selected
    assert not (folder / "dusk.twee").exists()
    click(355, 590)
    created = shot("created")
    verify()
    assert "harbour lights" in created and "start" in created and "passage map" in created, created
    print(f"PASS: inspected Bracken Pier, created {args.format} and opened Start")
