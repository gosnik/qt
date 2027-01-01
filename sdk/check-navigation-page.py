#!/usr/bin/env python3
"""Private Xvfb gate for the opt-in Novelist document navigation page."""
import argparse
import csv
import io
import os
from pathlib import Path
import runpy
import shutil
import subprocess as sp
import sys
import time

from qt_novelist import copy
from qt_xvfb import MARKDOWN_BUTTON, X, XT

p = argparse.ArgumentParser(description=__doc__)
p.add_argument("binary", type=Path)
p.add_argument("output", type=Path)
p.add_argument("cli", type=Path)
p.add_argument("--page", action="store_true", help="Stay in the formatted writer view")
p.add_argument("--revoke", action="store_true")
p.add_argument("--calibrate", action="store_true", help="Capture the expanded filter before running it")
args = p.parse_args()
out = args.output.resolve()
out.mkdir(parents=True, exist_ok=True)
editor = runpy.run_path(str(Path(__file__).with_name("measure-editor.py")))
scope = editor["desktop"].__wrapped__.__globals__
base = scope["fixture"]


def fixture(root, port, source):
    home = base(root, port, source)
    project = root / "project-first"
    package = root / "novelist"
    shutil.copytree("examples/workbenches/novelist", package)
    manifest = package / "plugin.toml"
    text = manifest.read_text()
    assert '"manuscript.ui"' in text
    manifest.write_text(text.replace('"manuscript.ui"', '"manuscript.ui", "document.navigation"', 1))
    entry = package / "init.rhai"
    entry.write_text(entry.read_text() + "\n" + Path("sdk/fixtures/navigation-page.rhai").read_text())
    env = dict(HOME=str(root), QT_CODING_AGENT_DIR=str(home), PATH=os.environ["PATH"])

    def wb(*cmd):
        return sp.check_output([args.cli.resolve(), "workbench", *map(str, cmd)],
                               cwd=project, env=env, text=True).strip()

    artifact = root / "novelist.wspkg"
    pin = wb("pack", package, artifact)
    wb("install", artifact, pin)
    wb("enable", pin)
    wb("activate", pin, "graph.story.read", "layout.compose", "manuscript.ui", "document.navigation")
    return home


scope["fixture"] = fixture
with editor["desktop"](args.binary.resolve(), 60) as (ui, display, server, root):
    path = root / "project-first/article.md"
    raw = "".join(
        f"## Chapter {i:03}\n\nProse for chapter {i:03}.\n\n" for i in range(159)
    ) + "## Chapter 159"
    path.write_bytes(raw.encode())

    def shot(name):
        time.sleep(.7)
        dest = out / (name + ".png")
        sp.run(["import", "-display", display, "-window", hex(ui.win), dest], check=True)
        return dest

    def click(x, y):
        ui.click(x, y)
        time.sleep(.5)

    def words(path):
        crop = sp.check_output(["convert", path, "-crop", "390x880+930+0", "-resize", "200%", "png:-"])
        tsv = sp.check_output(["tesseract", "stdin", "stdout", "--psm", "11", "tsv"],
                              input=crop, stderr=sp.DEVNULL).decode()
        return [r for r in csv.DictReader(io.StringIO(tsv), delimiter="\t") if r["text"].strip()]

    def locate(label, image):
        rows = words(image)
        norm = lambda s: "".join(c for c in s.lower() if c.isalnum())
        for i in range(len(rows)):
            for n in range(1, min(7, len(rows) - i) + 1):
                part = rows[i:i+n]
                if max(int(r["top"]) for r in part) - min(int(r["top"]) for r in part) > 35:
                    continue
                if norm(" ".join(r["text"] for r in part)) == norm(label):
                    left = min(int(r["left"]) for r in part)
                    right = max(int(r["left"]) + int(r["width"]) for r in part)
                    top = min(int(r["top"]) for r in part)
                    bottom = max(int(r["top"]) + int(r["height"]) for r in part)
                    return 930 + (left + right) // 4, (top + bottom) // 4
        raise AssertionError(f"Missing {label!r} in {image}")

    def control(label, name):
        click(*locate(label, shot(name)))

    def chord(key):
        ctrl = X.XKeysymToKeycode(ui.d, X.XStringToKeysym(b"Control_L"))
        XT.XTestFakeKeyEvent(ui.d, ctrl, 1, 0)
        X.XFlush(ui.d)
        time.sleep(.2)
        ui.key(key)
        time.sleep(.2)
        XT.XTestFakeKeyEvent(ui.d, ctrl, 0, 0)
        X.XFlush(ui.d)
        time.sleep(.5)

    def paste(text):
        # Keep a private-display clipboard owner alive until the paste completes.
        code = ("import tkinter as t,sys; r=t.Tk(); r.withdraw(); r.clipboard_clear(); "
                "r.clipboard_append(sys.argv[1]); r.update(); print('ready',flush=True); r.mainloop()")
        process = sp.Popen([sys.executable, "-c", code, text], stdout=sp.PIPE,
                           env=dict(os.environ, DISPLAY=display), text=True)
        try:
            assert process.stdout.readline().strip() == "ready"
            chord("v")
        finally:
            process.terminate()
            process.wait(timeout=3)

    editor["palette"](ui, "article")
    editor["palette"](ui, "compose")
    if not args.page:
        click(*MARKDOWN_BUTTON)  # Markdown source mode in Compose
    click(363, 815)
    shot("view")
    click(389, 785)
    ui.key("Escape")
    click(500, 230)
    chord("End")
    time.sleep(.3)
    suffix = " — Été à Noël"
    paste(suffix)
    shot("edited")
    assert path.read_bytes() == raw.encode(), "Draft was unexpectedly saved"
    editor["palette"](ui, "outline")
    shot("outline")
    click(1050, 114)  # Headings
    control("Filter headings", "filter-control")
    shot("filter-expanded")
    if args.calibrate:
        raise SystemExit(0)
    control("Run filter", "filter-run")
    first = shot("first-page")
    locate("Chapter 127", first)
    click(1051, 239)  # Next 32
    page = shot("second-page")
    row = locate("Chapter 159", page)
    if args.revoke:
        env = dict(HOME=str(root), QT_CODING_AGENT_DIR=str(root / "qt"), PATH=os.environ["PATH"])
        sp.run([args.cli.resolve(), "workbench", "revoke", "example.novelist.workbench"],
               cwd=path.parent, env=env, check=True)
    click(*row)
    result = shot("revoked" if args.revoke else "selected")
    if args.revoke:
        text = sp.check_output(["tesseract", result, "stdout", "--psm", "11"],
                               text=True, stderr=sp.DEVNULL).lower()
        assert any(s in text for s in ("stale", "revoked", "reload", "unavailable")), text
    else:
        selected = copy(ui, display)
        assert selected == ("" if args.page else "## ") + "Chapter 159" + suffix, repr(selected)
        # Replace the selected heading, then undo back to identical bytes.
        # Neither revision may retain a result from the earlier query.
        ui.key("x")
        time.sleep(.6)
        locate("Filter headings", shot("changed"))
        chord("z")
        time.sleep(.6)
        locate("Filter headings", shot("undo"))
        chord("a")
        time.sleep(.4)
        text = copy(ui, display)
        expected = (raw.replace("## ", "") if args.page else raw) + suffix
        assert text == expected, repr(text[-80:])
    assert path.read_bytes() == raw.encode(), "Draft was unexpectedly saved"
    assert not (path.parent / "novel.json").exists()
    assert not server.streams, "Unexpected provider request"
    print("PASS: revoked page refused" if args.revoke else "PASS: second-page Unicode heading selected")
