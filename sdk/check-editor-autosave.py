"""Exercise two pending Markdown drafts, Focus and a conflict on a private display."""
import argparse
import runpy
import time
from pathlib import Path

from qt_xvfb import MARKDOWN_BUTTON

editor = runpy.run_path(str(Path(__file__).with_name("measure-editor.py")))


def wait_save(path, expected, start):
    while path.read_bytes() != expected:
        if time.monotonic() - start > 5:
            raise AssertionError((path.name, path.read_bytes()[:20], expected[:20]))
        time.sleep(0.03)
    delay = time.monotonic() - start
    assert delay >= 1.98, (path.name, delay)
    print(path.name, round(delay, 2), flush=True)


def edit(ui, key):
    ui.key("2", "Control_L")
    time.sleep(0.12)
    ui.key("Home", "Control_L")
    time.sleep(0.15)
    return ui.key(key)


parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("binary", type=Path)
parser.add_argument("--source", action="store_true", help="Edit Markdown source instead of Page")
args = parser.parse_args()

with editor["desktop"](args.binary.resolve(), 60, second_draft=True) as (ui, _, _, root):
    article = root / "project-first/article.md"
    harbour = article.with_name("Harbour.md")
    text = article.read_bytes()
    editor["palette"](ui, "article")
    if args.source:
        ui.click(*MARKDOWN_BUTTON)  # Markdown source
        time.sleep(0.5)
    first = edit(ui, "w")
    time.sleep(0.16)
    editor["palette"](ui, "har", settle=0.1)
    second = edit(ui, "v")
    assert article.read_bytes() == text, "first draft saved before its idle deadline"
    assert text.startswith(b"# ")
    expected = b"w" + text if args.source else text[:2] + b"w" + text[2:]
    wait_save(article, expected, first)
    wait_save(harbour, b"vharbour\n", second)

    ui.key("Home", "Control_L")
    time.sleep(0.2)
    ui.key("Right", "Shift_L")
    time.sleep(0.2)
    ui.key("F10")
    time.sleep(0.65)
    ui.key("a", "Control_L")
    time.sleep(0.25)
    wait_save(harbour, b"xharbour\n", ui.key("x"))
    ui.key("F7")
    time.sleep(0.6)
    edit(ui, "z")
    time.sleep(0.55)
    harbour.write_bytes(b"external")
    time.sleep(2.6)
    assert harbour.read_bytes() == b"external"
    print("External edit preserved")
