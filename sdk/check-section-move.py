#!/usr/bin/env python3
"""Private Xvfb gate for reviewed Markdown section moves."""
import argparse
from pathlib import Path
import os
import runpy
import subprocess as sp
import time

from qt_novelist import install

parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("binary", type=Path)
parser.add_argument("output", type=Path)
parser.add_argument("cli", type=Path)
parser.add_argument("--calibrate", action="store_true")
parser.add_argument("--stale", action="store_true")
parser.add_argument("--revoke", action="store_true")
args = parser.parse_args()
args.output.mkdir(parents=True, exist_ok=True)
editor = runpy.run_path(str(Path(__file__).with_name("measure-editor.py")))
install(editor, args.cli)

with editor["desktop"](args.binary.resolve(), 60) as (ui, display, server, root):
    path = root / "project-first/article.md"
    raw = (Path("crates/qt-novel/tests/fixtures/outline-breakwater.md").read_text()
           + "\n## The tide\n\nÉté at sea.\n\n### Detail\n\nSky.\n")
    path.write_bytes(raw.encode())

    def shot(name):
        time.sleep(.8)
        sp.run(["import", "-display", display, "-window", hex(ui.win),
                args.output / (name + ".png")], check=True)

    def click(x, y):
        ui.click(x, y)
        time.sleep(.5)

    def save(expected):
        ui.key("s", "Control_L")
        deadline = time.monotonic() + 6
        while path.read_bytes() != expected.encode() and time.monotonic() < deadline:
            time.sleep(.1)
        assert path.read_bytes() == expected.encode(), path.read_text()

    editor["palette"](ui, "article")
    editor["palette"](ui, "compose")
    editor["palette"](ui, "outline")
    shot("outline")
    click(1050, 114)  # Headings
    shot("headings")
    if args.calibrate:
        raise SystemExit(0)
    click(1090, 243)  # The signal
    shot("selected")
    # The controls and preview positions are calibrated on the updated build.
    click(1150, 368)  # Move down
    shot("preview")
    preview = sp.check_output(["tesseract", args.output / "preview.png", "stdout", "--psm", "11"],
                              text=True, stderr=sp.DEVNULL).lower()
    assert "review section move" in preview and "the tide" in preview, preview
    if args.revoke:
        env = dict(HOME=str(root), QT_CODING_AGENT_DIR=str(root / "qt"), PATH=os.environ["PATH"])
        sp.run([args.cli.resolve(), "workbench", "revoke", "example.novelist.workbench"],
               cwd=path.parent, env=env, check=True)
        click(1080, 328)
        shot("revoked")
        status = sp.check_output(["tesseract", args.output / "revoked.png", "stdout", "--psm", "11"],
                                 text=True, stderr=sp.DEVNULL).lower()
        assert "stale" in status and "reload" in status, status
        ui.key("s", "Control_L")
        time.sleep(1)
        assert path.read_bytes() == raw.encode(), path.read_text()
        assert not (path.parent / "novel.json").exists()
        assert not server.streams
        print("PASS revoked preview cannot apply; draft bytes unchanged and no agent request")
        raise SystemExit(0)
    if args.stale:
        click(430, 265)
        ui.key("Home")
        time.sleep(.2)
        ui.key("x")
        time.sleep(.5)
        click(1080, 328)  # Attempt stale application.
        shot("stale")
        ui.key("s", "Control_L")
        time.sleep(1.5)
        changed = raw.replace("Astra was", "xAstra was", 1)
        assert path.read_bytes() == changed.encode(), path.read_text()
        print("PASS stale section move refused with exact changed bytes")
        raise SystemExit(0)
    click(1055, 295)  # Cancel
    assert path.read_bytes() == raw.encode()
    click(1150, 368)
    click(1080, 328)  # Apply to draft
    shot("applied")
    a = raw.index("## The signal")
    b = raw.index("## The tide")
    expected = raw[:a] + raw[b:] + "\n" + raw[a:b].rstrip("\n") + "\n"
    save(expected)
    ui.key("z", "Control_L")
    time.sleep(.4)
    save(raw)
    ui.key("y", "Control_L")
    time.sleep(.4)
    save(expected)
    shot("redo")
    click(1090, 311)  # The signal, now below The tide and Detail.
    click(1060, 368)  # Move up
    shot("reverse-preview")
    click(1080, 328)  # Apply to draft
    save(raw)
    shot("reversed")
    assert not (path.parent / "novel.json").exists()
    assert not server.streams
    print("PASS section move, cancel, undo and redo")
