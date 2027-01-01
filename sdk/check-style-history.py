#!/usr/bin/env python3
"""Verify Writer Style snapshot, alternate and recovery in a disposable private desktop."""
import argparse
import csv
import hashlib
import io
import json
from pathlib import Path
import re
import runpy
import shutil
import subprocess as sp
import time

from qt_novelist import install
from qt_xvfb import X, XT

parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("binary", type=Path)
parser.add_argument("output", type=Path)
parser.add_argument("cli", type=Path)
parser.add_argument("book", type=Path, help="Read-only Legacy Coast fixture")
args = parser.parse_args()
assert not any(p.is_symlink() for p in args.book.rglob("*"))
args.output.mkdir(parents=True, exist_ok=True)
editor = runpy.run_path(str(Path(__file__).with_name("measure-editor.py")))
install(editor, args.cli)
scope = editor["desktop"].__wrapped__.__globals__
fixture = scope["fixture"]
profile = Path(".qt/novelist/writer-style.json")


def prepare(root, port, source):
    home = fixture(root, port, source)
    project = root / "project-first"
    (project / "article.md").unlink()
    shutil.copytree(args.book, project, dirs_exist_ok=True)
    book = json.loads((project / "novel.json").read_text())
    scene = book["scenes"][0]
    path = Path("manuscript") / (scene["id"] + ".md")
    prose = (project / path).read_bytes()
    digest = hashlib.sha256(prose).hexdigest()
    record = {
        "revision": 1, "name": "Legacy voice", "preserve": "Keep the quiet cadence.",
        "avoid": "Avoid needless repetition.",
        "sources": [{"path": str(path), "label": scene["title"], "digest": digest,
                     "document_digest": digest, "selection": None, "summary": "",
                     "analyzer": "", "scene": scene["id"], "artifact": None, "citations": []}],
    }
    target = project / profile
    target.parent.mkdir(parents=True, exist_ok=True)
    target.write_text(json.dumps(record))
    return home


scope["fixture"] = prepare
with editor["desktop"](args.binary.resolve(), 60) as (ui, display, server, root):
    project = root / "project-first"
    snapshots = project / ".qt/snapshots"
    alternates = project / ".qt/alternates"
    initial = set(snapshots.iterdir())
    others = set(alternates.iterdir())
    original = (project / profile).read_bytes()
    # Track the manuscript and other non-.qt project files independently.
    protected = {p.relative_to(project): p.read_bytes() for p in project.rglob("*")
                 if p.is_file() and ".qt" not in p.relative_to(project).parts}

    def shot(name):
        time.sleep(.9)
        path = args.output / (name + ".png")
        sp.run(["import", "-display", display, "-window", hex(ui.win), path], check=True)
        return path

    def click(x, y):
        ui.click(x, y)
        time.sleep(.4)

    def enter(label):
        for letter in label:
            ui.key(letter)
            time.sleep(.07)

    editor["palette"](ui, "compose")
    click(1211, 66)
    click(1069, 350)
    shot("versions")
    click(1110, 378)
    enter("harbour")
    click(1092, 410)
    shot("saved")
    saved, = set(snapshots.iterdir()) - initial
    assert (saved / profile).read_bytes() == original
    click(1110, 456)
    enter("cove")
    click(1083, 486)
    shot("alternate")
    alternate, = set(alternates.iterdir()) - others
    assert (alternate / profile).read_bytes() == original

    revision = json.loads(original)
    revision["revision"] = 2
    revision["preserve"] = "Prefer clipped cadence."
    changed = json.dumps(revision).encode()
    (project / profile).write_bytes(changed)
    click(1150, 596)
    preview = shot("restore-review")
    text = sp.check_output(["tesseract", preview, "stdout", "--psm", "11"],
                           text=True, stderr=sp.DEVNULL)
    assert re.search(r"writer\s+style", text, re.I), text
    assert re.search(r"replace revision 2 with saved revision 1", " ".join(text.lower().split())), text
    click(1100, 745)  # Confirm restore in the reviewed version.
    deadline = time.monotonic() + 20
    while (project / profile).read_bytes() != original and time.monotonic() < deadline:
        time.sleep(.2)
    shot("restored")
    recovery, = set(snapshots.iterdir()) - initial - {saved}
    assert (project / profile).read_bytes() == original
    assert (recovery / profile).read_bytes() == changed
    assert (alternate / profile).read_bytes() == original
    assert all((project / p).read_bytes() == content for p, content in protected.items())
    assert not server.streams
    def right_click(label):
        norm = lambda s: "".join(c for c in s.lower() if c.isalnum())
        for attempt in range(10):
            path = shot(f"find-{label.replace(' ', '-')}-{attempt}")
            crop = sp.check_output(["convert", path, "-crop", "390x880+930+0", "-resize", "200%", "png:-"])
            tsv = sp.check_output(["tesseract", "stdin", "stdout", "--psm", "11", "tsv"],
                                  input=crop, stderr=sp.DEVNULL).decode()
            rows = [r for r in csv.DictReader(io.StringIO(tsv), delimiter="\t") if r["text"].strip()]
            for i in range(len(rows)):
                for n in range(1, min(5, len(rows) - i) + 1):
                    part = rows[i:i+n]
                    if max(int(r["top"]) for r in part) - min(int(r["top"]) for r in part) > 35:
                        continue
                    if norm(" ".join(r["text"] for r in part)) == norm(label):
                        x = min(int(r["left"]) for r in part)
                        right = max(int(r["left"]) + int(r["width"]) for r in part)
                        y = min(int(r["top"]) for r in part)
                        bottom = max(int(r["top"]) + int(r["height"]) for r in part)
                        click(930 + (x + right) // 4, (y + bottom) // 4)
                        return
            XT.XTestFakeMotionEvent(ui.d, -1, 1200, 730, 0)
            for _ in range(3):
                XT.XTestFakeButtonEvent(ui.d, 5, 1, 0)
                XT.XTestFakeButtonEvent(ui.d, 5, 0, 0)
                X.XFlush(ui.d)
                time.sleep(.07)
        raise AssertionError(f"Missing control {label}")

    right_click("Writing assistance")
    right_click("Writer Style")
    window = shot("writer-style-reopened")
    text = sp.check_output(["tesseract", window, "stdout", "--psm", "11"],
                           text=True, stderr=sp.DEVNULL)
    assert re.search(r"approved revision 1", " ".join(text.lower().split())), text
    assert all((project / p).read_bytes() == content for p, content in protected.items())
    (args.output / "observations.json").write_text(json.dumps({
        "snapshot_revision": 1, "recovery_revision": 2, "alternate_revision": 1,
        "other_project_files": "unchanged", "provider_requests": 0,
    }, indent=2) + "\n")
    print("PASS Writer Style review, snapshot, alternate, recovery and unrelated files")
