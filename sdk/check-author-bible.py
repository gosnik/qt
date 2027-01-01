#!/usr/bin/env python3
"""Verify the interactive publishing tools on a disposable Legacy Coast copy."""
import argparse
import csv
import io
import json
from pathlib import Path
import runpy
import shutil
import subprocess as sp
import time

from qt_novelist import install
from qt_xvfb import X, XT

p = argparse.ArgumentParser(description=__doc__)
p.add_argument("binary", type=Path)
p.add_argument("output", type=Path)
p.add_argument("cli", type=Path)
p.add_argument("book", type=Path)
modes = p.add_mutually_exclusive_group()
modes.add_argument("--static", choices=["html", "twee"])
modes.add_argument("--reveal", action="store_true")
modes.add_argument("--claim", choices=["belief", "secret", "fact"])
modes.add_argument("--entity", choices=["character", "location", "object", "organisation", "world"])
args = p.parse_args()
args.output.mkdir(parents=True, exist_ok=True)
assert not any(p.is_symlink() for p in args.book.rglob("*"))
original = {p.relative_to(args.book): p.read_bytes() for p in args.book.rglob("*") if p.is_file()}
editor = runpy.run_path(str(Path(__file__).with_name("measure-editor.py")))
install(editor, args.cli)
scope = editor["desktop"].__wrapped__.__globals__
fixture = scope["fixture"]


def prepare(root, port, source):
    home = fixture(root, port, source)
    project = root / "project-first"
    (project / "article.md").unlink()
    shutil.copytree(args.book, project, dirs_exist_ok=True)
    return home


scope["fixture"] = prepare
with editor["desktop"](args.binary.resolve(), 60) as (ui, display, server, root):
    project = root / "project-first"
    def shot(name):
        time.sleep(.6)
        path = args.output / (name + ".png")
        sp.run(["import", "-display", display, "-window", hex(ui.win), path], check=True)
        return path

    def locate(label):
        path = shot("search")
        tsv = sp.check_output(["tesseract", path, "stdout", "--psm", "11", "tsv"],
                              text=True, stderr=sp.DEVNULL)
        rows = [r for r in csv.DictReader(io.StringIO(tsv), delimiter="\t") if any(c.isalnum() for c in r["text"])]
        norm = lambda s: "".join(c for c in s.lower() if c.isalnum())
        for i, row in enumerate(rows):
            if int(row["left"]) <= 1015 or (label == "search" and int(row["top"]) < 65):
                continue
            for n in range(1, 7):
                part = rows[i:i+n]
                if norm(" ".join(r["text"] for r in part)) == norm(label):
                    x = min(int(r["left"]) for r in part)
                    y = min(int(r["top"]) for r in part)
                    return (x + max(int(r["left"])+int(r["width"]) for r in part))//2, (y + max(int(r["top"])+int(r["height"]) for r in part))//2
        return None

    def find(label):
        for _ in range(8):
            point = locate(label)
            if point:
                return point
            XT.XTestFakeMotionEvent(ui.d, -1, 1200, 740, 0)
            for _ in range(4):
                XT.XTestFakeButtonEvent(ui.d, 5, 1, 0)
                XT.XTestFakeButtonEvent(ui.d, 5, 0, 0)
                X.XFlush(ui.d)
                time.sleep(.07)
        raise AssertionError("Missing " + label)

    def click(label):
        ui.click(*find(label))
        time.sleep(.5)

    def field(point, value):
        if args.entity:
            print("Field", point, value, flush=True)
        ui.click(*point)
        time.sleep(.2)
        ui.key("a", "Control_L")
        time.sleep(.1)
        for c in value:
            ui.key({"-": "minus", ".": "period", "/": "slash"}.get(c, c))
            time.sleep(.04)

    def ocr(path):
        return sp.check_output(["tesseract", path, "stdout", "--psm", "11"],
                               text=True, stderr=sp.DEVNULL).lower()

    editor["palette"](ui, "compose")
    if args.claim or args.entity:
        if args.claim == "fact":
            editor["palette"](ui, "opening")
            time.sleep(.7)
            ui.key("p", "Control_L")
            time.sleep(.4)
            for c in "style":
                ui.key(c)
                time.sleep(.045)
            result = ocr(shot("quick-open"))
            assert "open project file" in result and "document" in result, result
            ui.key("Return")
            time.sleep(.65)
            assert "opened style" in ocr(shot("plain-file"))
        editor["palette"](ui, "opening")
    elif args.reveal:
        # Search without expanding the Files tree, alternating between both scenes.
        for query, title in [("opening", "opening"), ("channel 1", "return"),
                             ("scene-001", "opening")]:
            editor["palette"](ui, [{"-": "minus", " ": "space"}.get(c, c) for c in query])
            page = ocr(shot("opened-" + query))
            assert any("existing scene" in line and title in line for line in page.splitlines()), page

    ui.click(1211, 66)
    if args.entity:
        from qt_note_reveal import entity
        entity(project, args.entity, click, field, shot, find)
    elif args.claim:
        from qt_note_reveal import claim
        claim(project, args.claim, click, field, shot, find, ocr)
    elif args.reveal:
        from qt_note_reveal import check
        check(project, click, shot, find, ocr)
    else:
        click("Interactive publishing")
    if args.static:
        from qt_static_import import check
        check(project, args.static, click, field, shot, ocr, find)
    elif not (args.reveal or args.claim or args.entity):
        click("Author bible")
        shot("author-bible")
        # Story ID and destination are adjacent text fields; use the label to
        # locate the stable ID field immediately below it.
        x, y = find("Stable story ID")
        field((1150, y + 23), "coast")
        notebook = project / "story/notes.json"
        click("Publish author bible")
        shot("published")
        package = project / "author-bible"
        manifest = package / "author-bible.json"
        data = json.loads(manifest.read_text())
        assert data["schema"] == 1 and data["story_id"] == "coast", data
        saved = manifest.read_bytes()
        notebook_after = notebook.read_bytes()
        click("Verify saved bible")
        summary = ocr(shot("verified"))
        assert "verified" in summary and "schema 1" in summary, summary
        assert manifest.read_bytes() == saved and notebook.read_bytes() == notebook_after
        x, y = find("Stable story ID")
        field((1150, y + 23), "different")
        click("Verify saved bible")
        assert "different story" in ocr(shot("wrong-id"))
        field((1150, y + 23), "coast")
        # Corrupt only the disposable package, then restore it.
        corrupt = json.loads(saved)
        assert corrupt["scenes"]
        corrupt["scenes"][0]["id"] = "missing-scene"
        manifest.write_text(json.dumps(corrupt))
        click("Verify saved bible")
        error = ocr(shot("bad-scene"))
        assert "verified" not in error and "unknown scene" in error, error
        manifest.write_bytes(saved)
        dest = find("Author bible folder in project")
        field((1150, dest[1] + 23), "../outside")
        click("Verify saved bible")
        error = ocr(shot("unsafe-path"))
        assert "verified" not in error and "project-relative path" in error, error
        assert manifest.read_bytes() == saved and notebook.read_bytes() == notebook_after
    if args.claim or args.reveal or args.entity:
        for path, contents in original.items():
            if path.suffix == ".md":
                assert (project / path).read_bytes() == contents, path
assert original == {p.relative_to(args.book): p.read_bytes() for p in args.book.rglob("*") if p.is_file()}
print("PASS", args.static or args.claim or args.entity or ("scene disclosure" if args.reveal else "private author bible"))
