#!/usr/bin/env python3
"""Verify a saved reader route on a disposable Legacy Coast copy."""
import argparse
from pathlib import Path
import csv
import io
import json
import os
import runpy
import shutil
import subprocess as sp
import time
from qt_novelist import install
from qt_xvfb import X, XT, Desktop, child, window

p = argparse.ArgumentParser(description=__doc__)
p.add_argument("binary", type=Path)
p.add_argument("output", type=Path)
p.add_argument("cli", type=Path)
p.add_argument("book", type=Path)
p.add_argument("--calibrate", action="store_true")
args = p.parse_args()
assert not any(p.is_symlink() for p in args.book.rglob("*"))
args.output.mkdir(parents=True, exist_ok=True)
editor = runpy.run_path(str(Path(__file__).with_name("measure-editor.py")))
install(editor, args.cli)
scope = editor["desktop"].__wrapped__.__globals__
fixture = scope["fixture"]
graphpath = Path("story/structure.json")
original = (args.book / graphpath).read_bytes()
original_files = {p.relative_to(args.book): p.read_bytes() for p in args.book.rglob("*") if p.is_file()}


def prepare(root, port, source):
    home = fixture(root, port, source)
    project = root / "project-first"
    (project / "article.md").unlink()
    shutil.copytree(args.book, project, dirs_exist_ok=True)
    later = project / "reader-v2"
    manifest = later / "reader-package.json"
    data = json.loads(manifest.read_text())
    data["scenes"] = [{"id":"scene-002", "title":"Renamed Return"}, {"id":"scene-003", "title":"New Ending"}]
    data["choices"] = {"scene-002":[{"label":"Sail", "to":"scene-003"}]}
    data["endings"] = ["scene-003"]
    manifest.write_text(json.dumps(data, indent=2) + "\n")
    (later / "manuscript/scene-002.md").write_text("Changed reader prose.\n")
    (later / "manuscript/scene-003.md").write_text("New ending.\n")
    unrelated = project / "reader-other"
    shutil.copytree(later, unrelated)
    other = json.loads((unrelated / "reader-package.json").read_text())
    other["story_id"] = "other"
    (unrelated / "reader-package.json").write_text(json.dumps(other, indent=2) + "\n")
    return home


scope["fixture"] = prepare
with editor["desktop"](args.binary.resolve(), 60) as (ui, display, server, root):
    project = root / "project-first"
    graph = project / graphpath

    def shot(name):
        time.sleep(.8)
        sp.run(["import", "-display", display, "-window", hex(ui.win),
                args.output / (name + ".png")], check=True)

    def click(x, y):
        ui.click(x, y)
        time.sleep(.45)

    def find(label, right=False):
        image = sp.check_output(["import", "-display", display, "-window", hex(ui.win), "png:-"])
        data = sp.check_output(["tesseract", "stdin", "stdout", "--psm", "11", "tsv"],
                               input=image, stderr=sp.DEVNULL).decode()
        lines = {}
        for word in csv.DictReader(io.StringIO(data), delimiter="\t"):
            if not word["text"].strip():
                continue
            key = tuple(word[k] for k in ("block_num", "par_num", "line_num"))
            lines.setdefault(key, []).append(word)
        matches = []
        for words in lines.values():
            for start in range(len(words)):
                for end in range(start + 1, min(start + 5, len(words)) + 1):
                    part = words[start:end]
                    if " ".join(w["text"] for w in part).lower() == label.lower():
                        x = min(int(w["left"]) for w in part)
                        y = min(int(w["top"]) for w in part)
                        width = max(int(w["left"]) + int(w["width"]) for w in part) - x
                        height = max(int(w["top"]) + int(w["height"]) for w in part) - y
                        if not right or x > 1015:
                            matches.append((x + width // 2, y + height // 2))
        return matches

    def button(label, right=False, index=0):
        matches = find(label, right)
        assert len(matches) > index, (label, matches)
        click(*matches[index])

    def scroll(direction=5, count=8):
        XT.XTestFakeMotionEvent(ui.d, -1, 1200, 735, 0)
        for _ in range(count):
            XT.XTestFakeButtonEvent(ui.d, direction, 1, 0)
            XT.XTestFakeButtonEvent(ui.d, direction, 0, 0)
            X.XFlush(ui.d)
            time.sleep(.1)
        time.sleep(1)

    editor["palette"](ui, "compose")
    click(1211, 66)
    button("Editions", True)
    shot("editions")
    if args.calibrate: raise SystemExit(0)
    button("Compare", True)
    shot("compare")
    inputs = {p.relative_to(project): p.read_bytes() for folder in ("reader-v1", "reader-v2", "reader-other") for p in (project / folder).rglob("*") if p.is_file()}
    def enter(value):
        for c in value:
            ui.key({"-": "minus"}.get(c, c))
            time.sleep(.05)
    click(1100, 530)
    enter("reader-v1")
    click(1100, 582)
    enter("reader-v2")
    button("Compare editions", True)
    shot("report")
    scroll(5, 5)
    shot("report-detail")
    def text(name):
        crop = args.output / (name + "-crop.png")
        sp.run(["convert", args.output / (name + ".png"), "-crop", "300x740+1015+90", "-resize", "200%", crop], check=True)
        return sp.check_output(["tesseract", crop, "stdout", "--psm", "6"], text=True, stderr=sp.DEVNULL).lower()
    report = text("report-detail")
    for word in ("removed", "added", "renamed", "prose changed", "choice", "ending"):
        assert word in report, (word, report)
    click(1100, 206)
    ui.key("a", "Control_L")
    enter("reader-other")
    button("Compare editions", True)
    shot("unrelated")
    assert "unrelated" in text("unrelated"), text("unrelated")
    assert {p.relative_to(project): p.read_bytes() for folder in ("reader-v1", "reader-v2", "reader-other") for p in (project / folder).rglob("*") if p.is_file()} == inputs
    assert {p.relative_to(args.book): p.read_bytes() for p in args.book.rglob("*") if p.is_file()} == original_files
    print("PASS edition comparison and unrelated story refusal; both inputs unchanged")
