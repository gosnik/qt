#!/usr/bin/env python3
"""Exercise the Branches inspector on a disposable Legacy Coast copy in private Xvfb."""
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
from qt_xvfb import X, XT

p = argparse.ArgumentParser(description=__doc__)
p.add_argument("binary", type=Path)
p.add_argument("output", type=Path)
p.add_argument("cli", type=Path)
p.add_argument("book", type=Path)
p.add_argument("--calibrate", action="store_true")
p.add_argument("--map", action="store_true")
p.add_argument("--alternate", action="store_true")
p.add_argument("--blocked", action="store_true")
p.add_argument("--history", action="store_true", help="Verify reviewed branch undo/redo and stale refusal")
p.add_argument("--evidence", action="store_true", help="Verify source evidence and stale refusal")
args = p.parse_args()
if args.evidence:
    args.blocked = True
assert not (args.history and (args.blocked or args.alternate or args.map)), "--history is a separate mode"
assert not (args.evidence and (args.alternate or args.map)), "--evidence is a separate mode"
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
    # Exercise ordering and forward-compatible fields in the disposable graph.
    graph = project / graphpath
    data = json.loads(graph.read_bytes())
    data["future_graph"] = {"keep": True}
    data["choices"]["scene-002"][0]["future_choice"] = ["keep"]
    data["choices"]["scene-002"].append({"label": "Loop", "to": "scene-002"})
    if args.blocked:
        manifest = project / "novel.json"
        book = json.loads(manifest.read_text())
        book["scenes"].append(dict(book["scenes"][0], id="scene-003", title="Landing"))
        manifest.write_text(json.dumps(book))
        (project / "manuscript/scene-003.md").write_text("Beyond the gate.")
        data["choices"]["scene-001"] = [{"label": "Land", "to": "scene-003", "requires": ["ticket"]}]
        data["discoveries"] = {"scene-003": ["ticket"]}
        data["endings"] = ["scene-003"]
    graph.write_text(json.dumps(data, indent=2) + "\n")
    return home


scope["fixture"] = prepare
with editor["desktop"](args.binary.resolve(), 60) as (ui, display, _, root):
    project = root / "project-first"
    graph = project / graphpath
    baseline = {p: p.read_bytes() for p in project.rglob("*") if p.is_file()} if args.blocked else {}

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
    if args.alternate:
        original_copy = project
        alternates = project / ".qt/alternates"
        existing = set(alternates.iterdir())
        button("Versions", True)
        shot("versions")
        click(1110, 439)
        for key in "branchtest":
            ui.key(key)
            time.sleep(.07)
        click(1083, 469)
        time.sleep(1.5)
        alternate, = set(alternates.iterdir()) - existing
        shot("alternate-created")
        button("Open alternate", True)
        time.sleep(2)
        project = alternate
        graph = project / graphpath
        original_graph = (original_copy / graphpath).read_bytes()
        shot("alternate-open")
        click(1211, 66)
        shot("alternate-tools")
        env = dict(HOME=str(root), QT_CODING_AGENT_DIR=str(root / "qt"), PATH=os.environ["PATH"])
        pin = sp.check_output([args.cli.resolve(), "workbench", "pack", Path("examples/workbenches/novelist").resolve(), root / "alternate.wspkg"], cwd=alternate, env=env, text=True).strip()
        sp.check_call([args.cli.resolve(), "workbench", "activate", pin, "graph.story.read", "layout.compose", "manuscript.ui"], cwd=alternate, env=env)
        click(1100, 170)
        shot("alternate-packages")
        button("Reload project packages")
        time.sleep(1)
        click(921, 225)
        editor["palette"](ui, "compose")
        click(1211, 66)
        shot("alternate-reloaded")
    button("Branches", True)
    button("Load branches", True)
    time.sleep(1)
    shot("loaded")
    if args.blocked:
        scroll(count=19)
        shot("blocked")
        image = sp.check_output(["convert", args.output / "blocked.png", "-gravity", "East",
                                 "-crop", "302x880+0+0", "-resize", "200%", "png:-"])
        report = sp.check_output(["tesseract", "stdin", "stdout", "--psm", "6"],
                                 input=image, stderr=sp.DEVNULL).decode().lower()
        report = " ".join(report.split())
        assert "all exits blocked" in report and "on path" in report, report
        assert "scene-002" in report.split("on path")[1] and "return" in report.split("on path")[1], report
        assert "never available" in report and "unreachable" in report, report
        assert baseline == {p: p.read_bytes() for p in project.rglob("*") if p.is_file()}
        if args.evidence:
            choices = find("Show evidence")
            # The finding wraps across lines; its button is the second of the
            # three diagnostics confirmed above (blocked, never, unreachable).
            assert len(choices) == 3, ("missing evidence controls", choices)
            target = choices[1]
            click(*target)
            shot("evidence")
            panel = sp.check_output(["convert", args.output / "evidence.png", "-gravity", "East",
                                     "-crop", "302x880+0+0", "-resize", "250%", "png:-"])
            text = sp.check_output(["tesseract", "stdin", "stdout", "--psm", "6"],
                                   input=panel, stderr=sp.DEVNULL).decode().lower()
            normalized = " ".join(text.split()).replace("structure. json", "structure.json")
            assert "story/structure.json" in normalized and "/choices/scene-001/0" in normalized and "land" in normalized, normalized
            external = json.loads(graph.read_bytes())
            external["future_graph"]["external"] = True
            graph.write_text(json.dumps(external, indent=2) + "\n")
            changed = graph.read_bytes()
            choices = find("Show evidence")
            assert choices, "Show evidence disappeared after source changed"
            click(*min(choices, key=lambda point: abs(point[1] - target[1])))
            shot("evidence-stale")
            panel = sp.check_output(["convert", args.output / "evidence-stale.png", "-gravity", "East",
                                     "-crop", "302x880+0+0", "-resize", "250%", "png:-"])
            text = sp.check_output(["tesseract", "stdin", "stdout", "--psm", "6"], input=panel, stderr=sp.DEVNULL).decode().lower()
            assert "story graph changed" in text and "reload branches" in text, text
            assert graph.read_bytes() == changed
        assert original_files == {p.relative_to(args.book): p.read_bytes() for p in args.book.rglob("*") if p.is_file()}
        print("PASS blocked choice, path witness and unreachable destination")
        raise SystemExit(0)
    if args.map:
        button("Open branch map", True)
        shot("map")
    else:
        scroll()
    if args.calibrate:
        raise SystemExit(0)

    before_bytes = graph.read_bytes()
    before = json.loads(before_bytes)
    manuscript = (project / "novel.json").read_bytes()
    prose = {p: p.read_bytes() for p in (project / "manuscript").rglob("*.md")}
    if args.map:
        # The labelled edge opens its destination in the editor.
        click(140, 241)
        shot("followed")
        if not find("Open branch map", True):
            scroll(5, 3)
        button("Open branch map", True)
        shot("map-reopened")
        click(259, 241)  # first edge's Edit control
    else:
        button("Follow choice", True)
        shot("followed")
        scroll()
        button("Edit", True)
    shot("editing")
    matches = find("Choice label", True)
    assert matches, "Choice label missing"
    x, y = matches[0]
    click(x, y + 25)
    ui.key("a", "Control_L")
    time.sleep(.2)
    for key in "homeward":
        ui.key(key)
        time.sleep(.05)
    button("Save choice", True)
    time.sleep(1)
    after = json.loads(graph.read_bytes())
    expected = json.loads(json.dumps(before))
    expected["choices"]["scene-002"][0]["label"] = "homeward"
    assert after == expected, (after, expected)
    assert (project / "novel.json").read_bytes() == manuscript
    assert all(p.read_bytes() == data for p, data in prose.items())
    shot("saved")
    assert (args.book / graphpath).read_bytes() == original
    if args.history:
        def wait_graph(expected):
            deadline = time.monotonic() + 10
            while time.monotonic() < deadline:
                if json.loads(graph.read_bytes()) == expected:
                    return
                time.sleep(.1)
            raise AssertionError(("Graph did not reach expected state", json.loads(graph.read_bytes()), expected))
        scroll(4, 25)
        shot("history-controls")
        button("Undo branch edit", True)
        wait_graph(before)
        assert graph.read_bytes() == before_bytes, "Undo changed original graph bytes"
        shot("history-undo")
        # The focused button's border can prevent word-level OCR recognition.
        panel = sp.check_output(["convert", args.output / "history-undo.png",
                                 "-crop", "130x28+1043+611", "-resize", "400%", "png:-"])
        text = sp.check_output(["tesseract", "stdin", "stdout", "--psm", "7"], input=panel, stderr=sp.DEVNULL).decode().lower()
        assert "redo branch edit" in text, text
        click(1105, 625)
        wait_graph(after)
        shot("history-redo")
        external = json.loads(graph.read_bytes())
        external["future_graph"]["external"] = True
        graph.write_text(json.dumps(external, indent=2) + "\n")
        changed = graph.read_bytes()
        panel = sp.check_output(["convert", args.output / "history-redo.png",
                                 "-crop", "130x28+1043+611", "-resize", "400%", "png:-"])
        text = sp.check_output(["tesseract", "stdin", "stdout", "--psm", "7"], input=panel, stderr=sp.DEVNULL).decode().lower()
        assert "undo branch edit" in text, text
        click(1105, 625)
        time.sleep(1)
        shot("history-stale")
        assert graph.read_bytes() == changed
        panel = sp.check_output(["convert", args.output / "history-stale.png", "-gravity", "East",
                                 "-crop", "302x880+0+0", "-resize", "250%", "png:-"])
        notice = sp.check_output(["tesseract", "stdin", "stdout", "--psm", "6"],
                                 input=panel, stderr=sp.DEVNULL).decode().lower()
        assert "story graph changed" in notice and "reload branches" in notice, notice
        assert (project / "novel.json").read_bytes() == manuscript
        assert all(p.read_bytes() == data for p, data in prose.items())
        assert {p.relative_to(args.book): p.read_bytes() for p in args.book.rglob("*") if p.is_file()} == original_files
        print("PASS branch undo, redo and stale refusal")
        raise SystemExit(0)
    # A second edit must refuse a concurrent graph change.
    if not find("Edit", True):
        scroll(5, 3)
    button("Edit", True)
    shot("stale-edit")
    external = json.loads(graph.read_bytes())
    external["future_graph"]["external"] = True
    graph.write_text(json.dumps(external, indent=2) + "\n")
    external_bytes = graph.read_bytes()
    button("Save choice", True)
    time.sleep(1)
    assert graph.read_bytes() == external_bytes
    shot("stale-refused")
    panel = sp.check_output(["convert", args.output / "stale-refused.png", "-gravity", "East",
                             "-crop", "302x880+0+0", "-resize", "250%", "png:-"])
    notice = sp.check_output(["tesseract", "stdin", "stdout", "--psm", "6"],
                             input=panel, stderr=sp.DEVNULL).decode().lower()
    notice = " ".join(notice.split())
    assert "story graph changed" in notice and "reload branches" in notice, notice
    scroll(4)
    button("Reload branches", True, index=-1)
    time.sleep(1)
    button("Mark ending", True)
    shot("marked-ending")
    time.sleep(1)
    data = json.loads(graph.read_bytes())
    assert "scene-001" in data["endings"]
    button("Set as entry", True)
    time.sleep(1)
    data = json.loads(graph.read_bytes())
    assert data["entry"] == "scene-001"
    shot("entry-ending")
    assert (project / "novel.json").read_bytes() == manuscript
    assert all(p.read_bytes() == source for p, source in prose.items())
    assert (args.book / graphpath).read_bytes() == original
    if args.alternate:
        assert (original_copy / graphpath).read_bytes() == original_graph
    assert {p.relative_to(args.book): p.read_bytes() for p in args.book.rglob("*") if p.is_file()} == original_files
    print("PASS branch navigation, labelled edit, order, extra fields, stale refusal and source bytes")
