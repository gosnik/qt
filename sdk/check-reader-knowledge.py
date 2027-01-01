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
from qt_novelist import copy, install
from qt_xvfb import X, XT, Desktop, child, window

p = argparse.ArgumentParser(description=__doc__)
p.add_argument("binary", type=Path)
p.add_argument("output", type=Path)
p.add_argument("cli", type=Path)
p.add_argument("book", type=Path)
p.add_argument("--calibrate", action="store_true")
p.add_argument("--delayed", action="store_true", help="Review independently delayed reader and character reveals")
p.add_argument("--arrival", action="store_true", help="Review and withdraw one private path change")
p.add_argument("--local", action="store_true", help="Approve and leave a passage-local disclosure")
p.add_argument("--compound", action="store_true", help="Require an additional absent discovery for the delayed fact")
args = p.parse_args()
if args.arrival and (args.local or args.delayed or args.compound):
    p.error("Choose a single review workflow")
if args.local and (args.delayed or args.compound):
    p.error("--local requires immediate reveals")
if args.compound or args.local:
    args.delayed = True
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
    manifest = project / "novel.json"
    book = json.loads(manifest.read_text())
    for id_, title in [("scene-003", "Cliff"), ("scene-004", "Merge")]:
        scene = dict(book["scenes"][0], id=id_, title=title)
        book["scenes"].append(scene)
        (project / "manuscript" / (id_ + ".md")).write_text(title + " prose.\n")
    manifest.write_text(json.dumps(book, indent=2) + "\n")
    graph = {"schema": 1, "entry": "scene-002", "choices": {
        "scene-002": [{"label":"Harbor", "to":"scene-001"}, {"label":"Cliff", "to":"scene-003"}],
        "scene-001": [{"label":"Merge", "to":"scene-004"}],
        "scene-003": [{"label":"Merge", "to":"scene-004"}],
        "scene-004": [{"label":"Loop", "to":"scene-002"}]}}
    if args.delayed:
        graph["discoveries"] = {"scene-001": ["heard-bell"]}
        if args.compound:
            graph["discoveries"]["scene-003"] = ["saw-gull"]
    (project / graphpath).write_text(json.dumps(graph, indent=2) + "\n")
    notes = {"entities":[{"id":"kit", "name":"Kit", "kind":"character", "sources":[{"scene":"scene-002"}]}], "notes":[
        {"kind":"fact", "claim":"harborbell", "state":"approved", "sources":[{"scene":"scene-001"}], "known_by":[{"character_id":"kit", "scene":"scene-004"}]},
        {"kind":"fact", "claim":"cliffgull", "state":"approved", "sources":[{"scene":"scene-003"}], "known_by":[{"character_id":"kit", "scene":"scene-004"}]},
        {"kind":"fact", "claim":"rejectedsecret", "state":"rejected", "sources":[{"scene":"scene-002"}], "known_by":[{"character_id":"kit", "scene":"scene-002"}]}]}
    (project / "story/notes.json").write_text(json.dumps(notes, indent=2) + "\n")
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
                    if " ".join(w["text"] for w in part).strip("‘’“”\"'").lower() == label.lower():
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
    button("Reader preview", True)
    button("Start preview", True)
    shot("start")
    if args.calibrate: raise SystemExit(0)
    if args.delayed or args.arrival:
        def seek(label, right=True):
            for _ in range(12):
                matches = find(label, right)
                if matches:
                    click(*matches[0])
                    return
                scroll(5, 3)
            shot("missing-" + label)
            raise AssertionError(("Missing control", label))

        def fill(label, value):
            # The field follows its label in the inspector.
            matches = find(label, True)
            assert matches, label
            x, y = matches[-1]
            assert 120 < y < 820, (label, y)
            click(1170, y + 24)
            ui.key("a", "Control_L")
            for key in value:
                if key == "@":
                    ui.key("2", "Shift_L")
                else:
                    ui.key({" ": "space", "-": "minus"}.get(key, key))
                time.sleep(.045)
            time.sleep(.3)
            ui.key("a", "Control_L")
            actual = copy(ui, display)
            assert actual == value, (label, actual, value)

        button("Harbor", True)
        shot("delayed-source")
        if args.arrival:
            seek("Reader memory")
            seek("Load path memory")
            seek("Record a change")
            scroll(5, 4)
            shot("arrival-entry")
            for label, value in [("Property", "beacon"), ("New value", "lit"), ("Exact words", "existing scene")]:
                seek(label)
                for letter in value:
                    ui.key("space" if letter == " " else letter)
                    time.sleep(.04)
                ui.key("a", "Control_L")
                assert copy(ui, display) == value
            shot("arrival-filled")
            seek("Stage change")
            shot("arrival-review")
            ledger = project / ".qt/novelist/story-ledger.json"
            def events():
                data = json.loads(ledger.read_text())
                assert not data["events"]
                return data["arrivals"]
            assert len(events()) == 1 and "existing scene" in str(events())
            seek("Approve change")
            shot("arrival-approved")
            assert len(events()) == 2 and "Approved" in str(events()[-1])
            seek("Withdraw approval")
            shot("arrival-withdrawn")
            assert len(events()) == 3 and "Dismissed" in str(events()[-1])
            assert {p.relative_to(args.book): p.read_bytes() for p in args.book.rglob("*") if p.is_file()} == original_files
            print("PASS private arrival change staged, approved and withdrawn")
            raise SystemExit(0)
        seek("Route fact")
        seek("Add route fact")
        shot("delayed-form")
        fill("Discovery ID", "heard-bell")
        fill("Subject", "bell")
        fill("Fact", "the bell is cracked")
        # Enter the character before enabling Reader, which inserts a new
        # destination control above the character field.
        scroll(5, 3)
        shot("delayed-before-kit")
        x, y = find("Characters", True)[-1]
        click(x, y)
        ui.key("a", "Control_L")
        ui.key("2", "Shift_L")
        for key in "kit":
            ui.key(key)
        time.sleep(.4)
        ui.key("a", "Control_L")
        actual = copy(ui, display)
        assert actual == "@kit", actual
        matches = [(x, y) for x, y in find("Reader", True) if y > 400]
        assert matches, "Reader checkbox not visible"
        click(*matches[-1])
        shot("delayed-filled")
        if args.local:
            seek("Only in this passage")
            shot("local-selected")
        else:
            x, y = find("Reader learns", True)[-1]
            click(1170, y + 28)
            shot("delayed-destinations")
            matches = find("Merge", True)
            assert matches, "Merge reveal destination not offered"
            click(*matches[-1])
            shot("delayed-selected")
        if args.compound:
            seek("Add condition")
            scroll(5, 3)
            shot("compound-entry")
            fill("Also require discovery", "saw-gull")
            click(*find("Absent", True)[-1])
            shot("compound-selected")
        scroll(5, 3)
        seek("Review fact")
        shot("delayed-review")
        # The ticket must explicitly identify both audience destinations.
        image = sp.check_output(["convert", args.output / "delayed-review.png",
                                 "-crop", "305x780+1015+90", "-resize", "200%", "png:-"])
        review = sp.check_output(["tesseract", "stdin", "stdout", "--psm", "6"],
                                 input=image, stderr=sp.DEVNULL).decode().lower()
        if args.local:
            assert "passage" in review and "scene-001" in review, review
        else:
            assert "scene-004" in review and "scene-001" in review, review
        if args.compound:
            assert "saw-gull" in review and "absent" in review, review
        button("Approve fact", True)
        time.sleep(1.5)
        notes = json.loads((project / "story/notes.json").read_text())
        note, = [n for n in notes["notes"] if n.get("claim") == "the bell is cracked"]
        assert note["sources"][0]["scene"] == "scene-001", note
        assert note["reader_at"] == ["scene-001" if args.local else "scene-004"], note
        assert note["known_by"][0]["scene"] == "scene-001", note
        assert note["route_condition"]["flag"] == "heard-bell", note
        if args.compound:
            assert note["route_condition"]["additional"] == [{"flag": "saw-gull", "absent": True}], note
        (args.output / "delayed-note.json").write_text(json.dumps(note, indent=2) + "\n")
        assert {p.relative_to(args.book): p.read_bytes() for p in args.book.rglob("*") if p.is_file()} == original_files
        if args.local:
            assert note["route_condition"]["scope"] == "passage", note

            def inspect(name, present):
                scroll(4, 25)
                if present:
                    seek("Viewpoint and review")
                seek("Show viewpoint")
                scroll(5, 15)
                shot(name)
                image = sp.check_output(["convert", args.output / (name + ".png"),
                                         "-crop", "305x780+1015+90", "-resize", "200%", "png:-"])
                text = sp.check_output(["tesseract", "stdin", "stdout", "--psm", "6"],
                                       input=image, stderr=sp.DEVNULL).decode().lower()
                assert ("cracked" in text) == present, text
                assert present or "no sourced knowledge" in text, text

            inspect("local-harbor", True)
            scroll(4, 25)
            button("Merge", True)
            shot("local-left")
            inspect("local-merge", False)
            assert {p.relative_to(args.book): p.read_bytes() for p in args.book.rglob("*") if p.is_file()} == original_files
            print("PASS passage-local fact learned at Harbor and absent at Merge")
            raise SystemExit(0)
        print("PASS delayed reader reveal at Merge and Kit here; original book unchanged")
        raise SystemExit(0)
    button("Harbor", True)
    shot("harbor")
    click(1070, 747)
    shot("merge")
    scroll(5, 10)
    shot("lower")
    button("Viewpoint and review", True)
    scroll(5, 5)
    shot("view-controls")
    click(1120, 625)
    for key in "kit": ui.key(key)
    button("Show viewpoint", True)
    shot("kit-name")
    scroll(5, 4)
    shot("kit-name-result")
    click(1100, 390)
    ui.key("a", "Control_L")
    ui.key("2", "Shift_L")
    for key in "kit": ui.key(key)
    button("Show viewpoint", True)
    scroll(5, 5)
    button("Show viewpoint", True)
    scroll(5, 4)
    shot("kit-id")
    scroll(4, 15)
    shot("top-before-back")
    button("Back", True)
    shot("after-back-one")
    click(1068, 667)
    shot("after-back-two")
    click(1068, 779)
    shot("cliff")
    click(1070, 747)
    shot("cliff-merge")
    scroll(5, 15)
    shot("cliff-controls")
    button("Show viewpoint", True)
    scroll(5, 5)
    shot("kit-cliff")
    scroll(4, 15)
    shot("before-loop")
    click(1070, 763)
    shot("loop")
    button("Harbor", True)
    shot("loop-harbor")
    click(1070, 747)
    shot("loop-merge")
    scroll(5, 15)
    shot("loop-controls")
    button("Show viewpoint", True)
    scroll(5, 5)
    shot("kit-loop")
    def words(name):
        crop = args.output / (name + "-crop.png")
        sp.run(["convert", args.output / (name + ".png"), "-crop", "300x740+1015+90", "-resize", "200%", crop], check=True)
        return sp.check_output(["tesseract", crop, "stdout", "--psm", "6"], text=True, stderr=sp.DEVNULL).lower()
    for name in ("kit-name-result", "kit-id"):
        text = words(name)
        assert "harborbell" in text and "scene-001" in text and "scene-004" in text, (name, text)
        assert "cliffgull" not in text and "rejectedsecret" not in text, text
    text = words("kit-cliff")
    assert "cliffgull" in text and "scene-003" in text and "harborbell" not in text and "rejectedsecret" not in text, text
    text = words("kit-loop")
    assert "harborbell" in text and "cliffgull" in text and "rejectedsecret" not in text, text
    assert {p.relative_to(args.book): p.read_bytes() for p in args.book.rglob("*") if p.is_file()} == original_files
    print("PASS character name and ID, route disclosure, split/merge/back/loop")
