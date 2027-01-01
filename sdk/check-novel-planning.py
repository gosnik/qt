#!/usr/bin/env python3
"""Exercise plans, arcs, threads and chronology in the isolated manuscript UI."""
import argparse
import csv
import hashlib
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
p.add_argument("--calibrate", action="store_true")
p.add_argument("--reports-only", action="store_true", help="Calibrate reports with seeded records")
p.add_argument("--book", type=Path, help="Use a disposable copy of this existing manuscript")
args = p.parse_args()
args.output.mkdir(parents=True, exist_ok=True)
original = (args.book or Path("target/redesign/project-first")).resolve()
assert not any(f.is_symlink() for f in original.rglob("*"))
before = {str(f.relative_to(original)): f.read_bytes() for f in original.rglob("*") if f.is_file()}
editor = runpy.run_path(str(Path(__file__).with_name("measure-editor.py")))
install(editor, args.cli)
scope = editor["desktop"].__wrapped__.__globals__
fixture = scope["fixture"]


def setup(root, port, source):
    home = fixture(root, port, source)
    project = root / "project-first"
    shutil.copytree(original, project, dirs_exist_ok=True)
    book = project / "novel.json"
    data = json.loads(book.read_text())
    data["scenes"][0]["day"] = 5
    data["scenes"][1]["day"] = 2
    book.write_text(json.dumps(data))
    if args.reports_only:
        notes = project / "story/notes.json"
        data = json.loads(notes.read_text())
        data["plans"].append(dict(title="future ferry", state="planned", scene="scene-001", text="planned crossing"))
        data["arcs"].append(dict(title="crossing arc", state="active", beats=[dict(scene="scene-001", text="first turn")]))
        data["threads"].append(dict(title="ferry question", state="open", opened_scene="scene-001"))
        notes.write_text(json.dumps(data))
    return home


scope["fixture"] = setup
with editor["desktop"](args.binary.resolve(), 60) as (ui, display, server, root):
    project = root / "project-first"
    notebook = project / "story/notes.json"

    def shot(name):
        time.sleep(.6)
        path = args.output / (name + ".png")
        sp.run(["import", "-display", display, "-window", hex(ui.win), path], check=True)
        return path

    def locate(label, near=None):
        path = shot("search")
        tsv = sp.check_output(["tesseract", path, "stdout", "--psm", "11", "tsv"],
                              text=True, stderr=sp.DEVNULL)
        rows = [r for r in csv.DictReader(io.StringIO(tsv), delimiter="\t")
                if r["text"].strip() and int(r["left"]) > 1015]
        norm = lambda s: "".join(c for c in s.lower() if c.isalnum())
        matches = []
        for i, row in enumerate(rows):
            if int(row["left"]) <= 1015:
                continue
            for n in range(1, 7):
                part = rows[i:i+n]
                if not part or max(int(r["top"]) for r in part) - min(int(r["top"]) for r in part) > 19:
                    continue
                if norm(" ".join(r["text"] for r in part)) == norm(label):
                    matches.append(((min(int(r["left"]) for r in part) + max(int(r["left"])+int(r["width"]) for r in part))//2,
                                    (min(int(r["top"]) for r in part) + max(int(r["top"])+int(r["height"]) for r in part))//2))
        if not matches:
            return None
        return min(matches, key=lambda p: abs(p[1] - near)) if near is not None else matches[-1]

    def click(label):
        for _ in range(12):
            point = locate(label)
            if point:
                print("click", label, point, flush=True)
                ui.click(*point)
                time.sleep(.5)
                return
            XT.XTestFakeMotionEvent(ui.d, -1, 1200, 740, 0)
            for _ in range(4):
                XT.XTestFakeButtonEvent(ui.d, 5, 1, 0)
                XT.XTestFakeButtonEvent(ui.d, 5, 0, 0)
                X.XFlush(ui.d)
                time.sleep(.07)
        raise AssertionError("Missing " + label)

    def field(label, value, multiline=False):
        point = locate(label)
        if not point:
            raise AssertionError("Missing field " + label)
        ui.click(point[0], point[1] + 23)
        ui.key("a", "Control_L")
        for c in value:
            ui.key({" ": "space", ".": "period"}.get(c, c))
            time.sleep(.04)
        time.sleep(.3)

    if not args.book:
        editor["palette"](ui, "Breakwater")
    editor["palette"](ui, "compose")
    ui.click(1211, 66)
    if args.book:
        time.sleep(.7)
        ui.click(120, 510)  # Opening in the Legacy Coast navigator
        time.sleep(.8)
    shot("manuscript")
    if args.calibrate:
        raise SystemExit(0)
    click("Story bible")
    click("Load story bible")
    time.sleep(1)
    shot("loaded")
    if not args.reports_only:
        click("Plans, arcs and threads")
        shot("records")
        click("New scene plan")
        shot("plan-form")
        field("Title", "future ferry")
        field("Text", "planned crossing")
        click("Save")
        time.sleep(1)
        data = json.loads(notebook.read_text())
        assert data["plans"][-1]["title"] == "future ferry" and data["plans"][-1]["state"] == "planned", data
        click("Add arc beat")
        field("Title", "crossing arc")
        field("Text", "first turn")
        click("Save")
        time.sleep(1)
        data = json.loads(notebook.read_text())
        assert data["arcs"][-1]["title"] == "crossing arc" and data["arcs"][-1]["beats"][0]["text"] == "first turn", data
        click("Add beat")
        field("Text", "second turn")
        click("Save")
        time.sleep(1)
        data = json.loads(notebook.read_text())
        assert [b["text"] for b in data["arcs"][-1]["beats"]] == ["first turn", "second turn"], data
        click("Open thread")
        field("Title", "ferry question")
        click("Save")
        time.sleep(1)
        data = json.loads(notebook.read_text())
        assert data["threads"][-1]["title"] == "ferry question" and data["threads"][-1]["state"] == "open", data
        shot("open-thread")
        click("Resolve here")
        time.sleep(1)
        data = json.loads(notebook.read_text())
        assert data["threads"][-1]["state"] == "resolved", data
        click("Reopen")
        time.sleep(1)
        data = json.loads(notebook.read_text())
        assert data["threads"][-1]["state"] == "open", data
        shot("reopened-thread")
        assert data["notes"] == json.loads(before["story/notes.json"])["notes"]
    def scroll(button, n):
        XT.XTestFakeMotionEvent(ui.d, -1, 1030, 730, 0)
        for _ in range(n):
            XT.XTestFakeButtonEvent(ui.d, button, 1, 0)
            XT.XTestFakeButtonEvent(ui.d, button, 0, 0)
            X.XFlush(ui.d)
            time.sleep(.09)
        time.sleep(.5)

    def select_report(label):
        scroll(4, 4)
        point = locate("Run report")
        assert point
        ui.click(point[0] - 105, point[1])
        time.sleep(.5)
        option = locate(label, near=point[1])
        if not option and label == "arcs" and point[1] > 700:
            # At the bottom of the inspector the popup opens upward.
            # The selected threads row is three rows above Run report.
            ui.click(point[0] - 120, point[1] - 62)
            time.sleep(.5)
            return
        if not option:
            XT.XTestFakeMotionEvent(ui.d, -1, 1100, max(100, point[1] - 45), 0)
            for _ in range(6):
                XT.XTestFakeButtonEvent(ui.d, 5, 1, 0)
                XT.XTestFakeButtonEvent(ui.d, 5, 0, 0)
                X.XFlush(ui.d)
                time.sleep(.1)
            option = locate(label, near=point[1])
        assert option, label
        ui.click(*option)
        time.sleep(.5)

    def report_text(name):
        texts = []
        for suffix in ("", "-lower"):
            path = shot(name + suffix)
            texts.append(sp.check_output(["tesseract", path, "stdout", "--psm", "11"],
                                         text=True, stderr=sp.DEVNULL).lower())
            if not suffix:
                scroll(5, 4)
        text = " ".join(texts)
        (args.output / (name + ".txt")).write_text(text)
        return text

    # Close the notebook before opening Research so the report controls
    # remain reachable in the narrow inspector.
    for _ in range(24):
        XT.XTestFakeMotionEvent(ui.d, -1, 1200, 300, 0)
        XT.XTestFakeButtonEvent(ui.d, 4, 1, 0)
        XT.XTestFakeButtonEvent(ui.d, 4, 0, 0)
        X.XFlush(ui.d)
        time.sleep(.03)
    time.sleep(.5)
    click("Story bible")
    click("Research")
    shot("research")
    click("Run report")
    time.sleep(1)
    timeline = report_text("timeline")
    assert "day 5" in timeline and "day 2" in timeline, timeline
    select_report("outline")
    click("Run report")
    time.sleep(1)
    outline = report_text("outline")
    assert "not canon" in outline and "future ferry" in outline and "rossing arc" in outline, outline
    select_report("pacing")
    click("Run report")
    time.sleep(1)
    pacing = report_text("pacing")
    assert "90000" in pacing.replace(",", "") and "scenes" in pacing, pacing
    select_report("continuity")
    click("Run report")
    time.sleep(1)
    continuity = report_text("continuity")
    assert "conflict chronology" in continuity and "open thread" in continuity, continuity
    assert "future ferry" not in continuity, continuity
    assert "ferry question" in continuity, continuity
    select_report("threads")
    click("Run report")
    time.sleep(1)
    threads = report_text("threads")
    assert "ferry question" in threads and "open" in threads, threads
    select_report("arcs")
    click("Run report")
    time.sleep(1)
    arcs = report_text("arcs")
    assert "rossing arc" in arcs and "first turn" in arcs and "second turn" in arcs, arcs
    assert not server.streams
assert before == {str(f.relative_to(original)): f.read_bytes() for f in original.rglob("*") if f.is_file()}
print("PASS scene plan, arc beats, thread resolve/reopen, timeline, outline, pacing, continuity and original isolation")
