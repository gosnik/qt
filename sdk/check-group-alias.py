#!/usr/bin/env python3
"""Private desktop gate for a reviewed name change across two open drafts."""
import argparse
import csv
import io
import json
import os
from pathlib import Path
import runpy
import subprocess as sp
import time

from qt_novelist import copy, install
from qt_xvfb import X, XT

p = argparse.ArgumentParser(description=__doc__)
p.add_argument("binary", type=Path)
p.add_argument("output", type=Path)
p.add_argument("cli", type=Path)
p.add_argument("--page", action="store_true", help="Verify the formatted page")
m = p.add_mutually_exclusive_group()
m.add_argument("--local-undo", action="store_true", help="Test Ctrl+Z against a prior unsaved edit")
m.add_argument("--stale", action="store_true", help="Change Fog on disk after preview")
m.add_argument("--revoke", action="store_true", help="Revoke the package before applying")
p.add_argument("--calibrate", action="store_true", help="Stop after opening the group preview")
args = p.parse_args()
out = args.output.resolve()
out.mkdir(parents=True, exist_ok=True)
editor = runpy.run_path(str(Path(__file__).with_name("measure-editor.py")))
install(editor, args.cli)

a = '# Water\n\nAstra waits.\n\nA second **Astra**.\n\n`Astra` and [here](Astra).\n'
f = '# Fog\n\nAstra follows the ferry.\n\n**Astra** listens.\n'
aa = a.replace("Astra waits", "Mara waits").replace("**Astra**", "**Mara**")
ff = f.replace("Astra follows", "Mara follows").replace("**Astra**", "**Mara**")

scope = editor["desktop"].__wrapped__.__globals__
base = scope["fixture"]


def fixture(root, port, source):
    home = base(root, port, source)
    project = root / "project-first"
    article, fog = project / "article.md", project / "Fog.md"
    article.write_bytes(a.encode())
    fog.write_bytes(f.encode())
    notebook = project / "story/notes.json"
    notebook.parent.mkdir(parents=True, exist_ok=True)
    notebook.write_text(json.dumps({"entities": [{"id": "astra", "kind": "character",
                       "name": "Astra", "confirmed_aliases": ["Astra", "Mara"]}]}))
    return home


scope["fixture"] = fixture
with editor["desktop"](args.binary.resolve(), 60) as (ui, display, server, root):
    project = root / "project-first"
    article, fog = project / "article.md", project / "Fog.md"
    notebook = project / "story/notes.json"
    original_notebook = notebook.read_bytes()

    def shot(name):
        time.sleep(.7)
        dest = out / (name + ".png")
        sp.run(["import", "-display", display, "-window", hex(ui.win), dest], check=True)
        return dest

    def click(x, y):
        ui.click(x, y)
        time.sleep(.5)

    def crop_words(image):
        crop = sp.check_output(["convert", image, "-crop", "390x880+930+0", "-resize", "200%", "png:-"])
        tsv = sp.check_output(["tesseract", "stdin", "stdout", "--psm", "11", "tsv"],
                              input=crop, stderr=sp.DEVNULL).decode()
        return [r for r in csv.DictReader(io.StringIO(tsv), delimiter="\t") if r["text"].strip()]

    def locate(label, image):
        rows = crop_words(image)
        norm = lambda s: "".join(c for c in s.lower() if c.isalnum())
        for i in range(len(rows)):
            for n in range(1, min(8, len(rows)-i) + 1):
                part = rows[i:i+n]
                if max(int(r["top"]) for r in part) - min(int(r["top"]) for r in part) > 35:
                    continue
                if norm(" ".join(r["text"] for r in part)) == norm(label):
                    left = min(int(r["left"]) for r in part)
                    right = max(int(r["left"]) + int(r["width"]) for r in part)
                    top = min(int(r["top"]) for r in part)
                    bottom = max(int(r["top"]) + int(r["height"]) for r in part)
                    return 930 + (left + right) // 4, (top + bottom) // 4
        return None

    def control(label, name, scroll=False):
        for attempt in range(7 if scroll else 1):
            image = shot(name if attempt == 0 else f"{name}-scroll-{attempt}")
            pos = locate(label, image)
            if pos:
                click(*pos)
                return
            # Scroll only the right dock. Keep screenshots for coordinate calibration.
            XT.XTestFakeMotionEvent(ui.d, -1, 1250, 720, 0)
            for _ in range(4):
                XT.XTestFakeButtonEvent(ui.d, 5, 1, 0)
                XT.XTestFakeButtonEvent(ui.d, 5, 0, 0)
                X.XFlush(ui.d)
                time.sleep(.06)
        raise AssertionError(f"Missing control {label!r}; see {out}")

    def chord(key):
        ctrl = X.XKeysymToKeycode(ui.d, X.XStringToKeysym(b"Control_L"))
        XT.XTestFakeKeyEvent(ui.d, ctrl, 1, 0)
        X.XFlush(ui.d)
        time.sleep(.15)
        ui.key(key)
        time.sleep(.2)
        XT.XTestFakeKeyEvent(ui.d, ctrl, 0, 0)
        X.XFlush(ui.d)
        time.sleep(.4)

    def read_buffer(name, expected):
        editor["palette"](ui, name)
        # The source view is shared with the ordinary Markdown editor.
        click(500, 230)
        chord("a")
        time.sleep(.4)
        actual = copy(ui, display)
        if args.page:
            expected = expected.removeprefix("# ").replace("**", "").replace("[here](Astra)", "here")
        assert actual == expected, (name, actual, expected)

    def save(name):
        editor["palette"](ui, name)
        chord("s")
        time.sleep(1.5)

    def unchanged():
        assert article.read_bytes() == a.encode(), article.read_bytes()
        assert fog.read_bytes() == f.encode(), fog.read_bytes()
        assert notebook.read_bytes() == original_notebook
        assert not (project / "novel.json").exists()
        assert not server.streams

    # Open both buffers before selecting the origin. Source is used throughout.
    editor["palette"](ui, "fog")
    editor["palette"](ui, "article")
    editor["palette"](ui, "compose")
    if not args.page:
        click(614, 184)  # Markdown, below the open tab strip.
    click(363, 815)  # View
    shot("view")
    click(389, 785)  # Autosave off
    ui.key("Escape")
    if args.local_undo:
        click(510, 243)
        chord("End")
        ui.key("x")
        time.sleep(.6)
        shot("prior-edit")
    editor["palette"](ui, "outline")
    shot("outline")
    click(1130, 114)  # Story
    shot("story")
    click(1230, 247)  # Go to profile
    shot("profile")
    control("Include open drafts", "include-drafts", scroll=True)
    control("Fog.md", "select-fog", scroll=True)
    control("Preview name change", "preview-button", scroll=True)
    preview = shot("preview")
    if args.calibrate:
        raise SystemExit(0)
    # The review must identify both files before any changes are applied.
    assert locate("article.md", preview) and locate("Fog.md", preview), "Review must name both drafts"
    unchanged()

    if args.stale or args.revoke:
        apply = locate("Apply to 2 drafts", preview)
        assert apply, "Expected an actionable preview before the external change"
        if args.stale:
            altered = f.replace("follows", "follows!")  # External revision after review.
            fog.write_bytes(altered.encode())
        else:
            env = dict(HOME=str(root), QT_CODING_AGENT_DIR=str(root / "qt"), PATH=os.environ["PATH"])
            sp.run([args.cli.resolve(), "workbench", "revoke", "example.novelist.workbench"],
                   cwd=project, env=env, check=True)
        click(*apply)  # Attempt the previously valid action, even if already withdrawn.
        result = shot("refused")
        text = sp.check_output(["tesseract", result, "stdout", "--psm", "11"],
                               text=True, stderr=sp.DEVNULL).lower()
        assert any(word in text for word in ("draft changed", "changed on disk", "stale", "reload", "out of date")), text
        read_buffer("article", a)
        assert article.read_bytes() == a.encode()
        assert fog.read_bytes() == (altered if args.stale else f).encode()
        assert notebook.read_bytes() == original_notebook and not server.streams
        print("PASS: stale or revoked group change refused")
        raise SystemExit(0)

    control("Cancel", "cancel-preview", scroll=True)
    unchanged()
    control("Preview name change", "preview-again", scroll=True)
    control("Apply to 2 drafts", "apply-group", scroll=True)
    shot("applied")
    unchanged()
    if args.local_undo:
        click(510, 240)
        chord("z")
        read_buffer("article", a+"x")
        read_buffer("fog", ff)
        unchanged()
        print("PASS local Undo preserved prior edit and second draft")
        raise SystemExit(0)
    read_buffer("article", aa)
    read_buffer("fog", ff)
    control("Undo name change", "undo-group", scroll=True)
    shot("undone")
    unchanged()
    read_buffer("fog", f)
    read_buffer("article", a)
    control("Redo name change", "redo-group", scroll=True)
    shot("redone")
    unchanged()

    # Verify both live buffers in the source editor, then explicitly save each.
    read_buffer("fog", ff)
    read_buffer("article", aa)
    save("article")
    save("fog")
    assert article.read_bytes() == aa.encode(), article.read_bytes()
    assert fog.read_bytes() == ff.encode(), fog.read_bytes()
    assert notebook.read_bytes() == original_notebook
    assert not (project / "novel.json").exists() and not server.streams
    shot("saved")
    print("PASS: two-draft preview, cancel, apply, undo, redo, source and explicit saves")
