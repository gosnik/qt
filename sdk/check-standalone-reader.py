#!/usr/bin/env python3
"""Verify a standalone reader package and author import on private Xvfb."""
import argparse
import csv
import io
import json
import os
from pathlib import Path
import re
import runpy
import shutil
import subprocess as sp
import time

from qt_novelist import copy, install
from qt_xvfb import Desktop, X, XT, child, window

p = argparse.ArgumentParser(description=__doc__)
p.add_argument("binary", type=Path)
p.add_argument("output", type=Path)
p.add_argument("cli", type=Path)
p.add_argument("edition", type=Path, help="Reader package within the original Legacy Coast book")
a = p.parse_args()
book = a.edition.resolve().parent
assert (book / "novel.json").is_file() and (a.edition / "reader-package.json").is_file()
assert not any(p.is_symlink() for p in book.rglob("*"))
original = {p.relative_to(book): p.read_bytes() for p in book.rglob("*") if p.is_file()}
a.output.mkdir(parents=True, exist_ok=True)
editor = runpy.run_path(str(Path(__file__).with_name("measure-editor.py")))
install(editor, a.cli)
scope = editor["desktop"].__wrapped__.__globals__
fixture = scope["fixture"]


def prepare(root, port, source):
    home = fixture(root, port, source)
    project = root / "project-first"
    (project / "article.md").unlink()
    shutil.copytree(a.edition, project, dirs_exist_ok=True)
    return home


scope["fixture"] = prepare
with editor["desktop"](a.binary.resolve(), 60) as (ui, display, server, root):
    reader = root / "project-first"
    assert not (reader / "novel.json").exists()

    def shot(name):
        time.sleep(.7)
        path = a.output / (name + ".png")
        sp.run(["import", "-display", display, "-window", hex(ui.win), path], check=True)
        return path

    def find(label):
        data = sp.check_output(["import", "-display", display, "-window", hex(ui.win), "png:-"])
        tsv = sp.check_output(["tesseract", "stdin", "stdout", "--psm", "11", "tsv"],
                              input=data, stderr=sp.DEVNULL).decode()
        rows = [r for r in csv.DictReader(io.StringIO(tsv), delimiter="\t")
                if r["text"].strip() and int(r["left"]) > 1015]
        norm = lambda s: "".join(c for c in s.lower() if c.isalnum())
        matches = []
        for i in range(len(rows)):
            for n in range(1, 7):
                part = rows[i:i+n]
                if not part or max(int(r["top"]) for r in part) - min(int(r["top"]) for r in part) > 19:
                    continue
                if norm(" ".join(r["text"] for r in part)) == norm(label):
                    x = min(int(r["left"]) for r in part)
                    y = min(int(r["top"]) for r in part)
                    matches.append(((x + max(int(r["left"])+int(r["width"]) for r in part))//2,
                                    (y + max(int(r["top"])+int(r["height"]) for r in part))//2))
        return matches

    def scroll():
        XT.XTestFakeMotionEvent(ui.d, -1, 1200, 735, 0)
        for _ in range(5):
            XT.XTestFakeButtonEvent(ui.d, 5, 1, 0)
            XT.XTestFakeButtonEvent(ui.d, 5, 0, 0)
            X.XFlush(ui.d)
            time.sleep(.08)
        time.sleep(.5)

    def point(label):
        for _ in range(10):
            matches = find(label)
            if matches:
                return matches[-1]
            scroll()
        raise AssertionError("Missing control " + label)

    def click(label):
        ui.click(*point(label))
        time.sleep(.5)

    def fill(label, value):
        x, y = point(label)
        ui.click(1170, y + 23)
        ui.key("a", "Control_L")
        for c in value:
            ui.key({" ": "space", "-": "minus", ".": "period"}.get(c, c))
            time.sleep(.035)
        time.sleep(.3)
        ui.key("a", "Control_L")
        assert copy(ui, display) == value, label

    editor["palette"](ui, "compose")
    ui.click(1211, 66)
    time.sleep(.5)
    click("Read edition")
    shot("reader-only-entry")
    # A blank folder selects the package at the project root.
    click("Open reader edition")
    shot("reader-only-open")
    fill("Exact passage from this scene", "again")
    fill("Reader comment", "clarify this return")
    click("Add anchored comment")
    shot("reader-only-comment")
    click("Export reader comments")
    time.sleep(1.5)
    feedback = reader / "reader-feedback.json"
    exchange = json.loads(feedback.read_text())
    assert exchange["story_id"] == "coast", exchange
    comment, = exchange["comments"]
    assert (comment["scene"], comment["quote"], comment["comment"]) == (
        "scene-002", "again", "clarify this return"), comment
    assert not (reader / "novel.json").exists()
    edition_prefix = a.edition.resolve().relative_to(book)
    assert all((reader / p.relative_to(edition_prefix)).read_bytes() == data
               for p, data in original.items() if p.is_relative_to(edition_prefix))
    (a.output / "reader-feedback.json").write_bytes(feedback.read_bytes())

    # Import into a separate complete author copy with its own project grant.
    author = root / "author" / "project-first"
    author.parent.mkdir()
    shutil.copytree(book, author)
    shutil.copy2(feedback, author / "reader-feedback.json")
    env = dict(HOME=str(root), PATH=os.environ["PATH"], DISPLAY=display,
               QT_CODING_AGENT_DIR=str(root / "qt"), XDG_RUNTIME_DIR=str(root), WGPU_BACKEND="vulkan")
    cli = a.cli.resolve()
    def workbench(*cmd):
        return sp.check_output([cli, "workbench", *cmd], cwd=author, env=env, text=True).strip()
    pin = workbench("pack", Path("examples/workbenches/novelist").resolve(), root / "author.wspkg")
    workbench("activate", pin, "graph.story.read", "layout.compose", "manuscript.ui")
    os.kill(server.app_pid, 15)
    time.sleep(1)
    with child([a.binary.resolve(), "--cwd", author, "--no-extensions"], env=env, cwd=author) as app:
        ui = Desktop(ui.d, window(display, app))
        time.sleep(1)
        editor["palette"](ui, "compose")
        ui.click(1211, 66)
        time.sleep(.5)
        click("Editions")
        time.sleep(1.5)
        ui.click(1083, 477)
        time.sleep(1)
        shot("author-feedback-form")
        fill("Stable story ID", "coast")
        shot("author-story-id")
        fill("Original edition folder", "reader-v2")
        fill("Feedback JSON in project", "reader-feedback.json")
        click("Import feedback")
        time.sleep(1.5)
        shot("author-import")
        inbox = json.loads((author / ".qt/editorial-feedback.json").read_text())
        record, = [r for r in inbox["records"].values() if r["item"]["id"] == comment["id"]]
        assert record["item"] == comment and record["status"] == "pending", record
        assert record["original_line"] == 1, record
        (a.output / "imported-record.json").write_text(json.dumps(record, indent=2) + "\n")
    assert {p.relative_to(book): p.read_bytes() for p in book.rglob("*") if p.is_file()} == original
    assert not server.streams
print("PASS standalone reader comment export and separate author import; originals unchanged")
