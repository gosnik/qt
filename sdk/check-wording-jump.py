"""Private desktop test of a local phrase rule over unsaved Markdown."""
import argparse
from pathlib import Path
import runpy
import subprocess as sp
import time
from qt_novelist import copy, install

parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("binary", type=Path)
parser.add_argument("output", type=Path)
parser.add_argument("cli", type=Path)
args = parser.parse_args()
args.output.mkdir(parents=True, exist_ok=True)
editor = runpy.run_path(str(Path(__file__).with_name("measure-editor.py")))
install(editor, args.cli)
with editor["desktop"](args.binary.resolve(), 60) as (ui, display, server, root):
    path = root / "project-first/article.md"
    raw = "# Water\n\nCafé 🌊 at the pier.\n\nA second **pier**.\n\n`pier` and [here](pier).\n"
    path.write_text(raw)

    def shot(name):
        time.sleep(.8)
        sp.run(["import", "-display", display, "-window", hex(ui.win),
                args.output / (name + ".png")], check=True)

    editor["palette"](ui, "article")
    editor["palette"](ui, "compose")
    editor["palette"](ui, "outline")
    shot("outline")
    ui.click(1190, 114)
    time.sleep(.45)
    for key in "pier":
        ui.key(key)
        time.sleep(.12)
    shot("matches")

    def words(name):
        return sp.check_output(["tesseract", args.output / (name + ".png"), "stdout",
                                "--psm", "11"], text=True, stderr=sp.DEVNULL).lower()

    result = words("matches")
    assert "2 matches" in result and "line 3" in result and "line 5" in result, result
    ui.click(1068, 307)
    shot("second")
    assert copy(ui, display) == "pier"
    ui.key("x")
    shot("changed")
    assert "line 5" not in words("changed") and "line 3" in words("changed")
    time.sleep(1.5)
    assert path.read_text() == raw.replace("**pier**", "**x**"), path.read_text()
    ui.key("z", "Control_L")
    shot("undo")
    assert "2 matches" in words("undo")
    ui.click(1090, 275)
    shot("first")
    assert copy(ui, display) == "pier"
    assert path.read_text() == raw
    assert not (path.parent / "novel.json").exists()
    assert not server.streams
    print("PASS prose-only matches, both jumps, live update, exact format and undo")
