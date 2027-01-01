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
p.add_argument("--case", choices=("linear", "dead-end", "missing", "inventory", "ledger", "audit", "counter", "storylet", "motif", "feelings"))
p.add_argument("--outcomes", action="store_true", help="Compare exports from a saved outcome and a different current route")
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
    if args.case == "feelings":
        contracts = project / ".qt/novelist/passage-contracts.json"
        contracts.write_text(json.dumps({
            "schema": 1, "revision": 1,
            "scenes": {"scene-001": {"emotions": [{"character":"ada", "entry":"", "exit":"calm"}]}},
        }, indent=2) + "\n")
        return home
    if args.case == "motif":
        # Visit one crosses the inspector's page boundary. The second hit
        # starts on page two, after multibyte letters and a first occurrence.
        (project / "manuscript/scene-001.md").write_text("tide " + "é " * 684 + "tide at dusk.")
        (project / "manuscript/scene-002.md").write_text("A tide returns.")
        return home
    if args.case == "ledger":
        return home
    if args.case == "storylet":
        graph = project / graphpath
        data = json.loads(graph.read_bytes())
        data["choices"] = {
            "scene-001": [{"label": "Look", "to":"scene-002"}],
            "scene-002": [{"label": "Return", "to":"scene-001"}],
            "scene-003": [{"label": "Continue", "to":"scene-002"}],
        }
        data["endings"] = []
        graph.write_text(json.dumps(data, indent=2) + "\n")
        (project / ".qt/reading-routes.json").unlink(missing_ok=True)
        return home
    if args.case == "counter":
        graph = project / graphpath
        data = json.loads(graph.read_bytes())
        data["choices"]["scene-001"] = [
            {"label": "Collect", "to": "scene-001"},
            {"label": "Spend", "to": "scene-001", "rules": {"counter": {"id": "coins", "min": 2, "add": -2}}},
            {"label": "Finish", "to": "scene-002"},
        ]
        graph.write_text(json.dumps(data, indent=2) + "\n")
        (project / ".qt/reading-routes.json").unlink(missing_ok=True)
        return home
    if args.case == "audit":
        graph = project / graphpath
        data = json.loads(graph.read_bytes())
        data["choices"]["scene-001"] = [
            {"label": "Look", "to": "scene-002"},
            {"label": "Detour", "to": "scene-003"},
            {"label": "Skip", "to": "scene-003", "rules": {"grant": ["key"]}},
        ]
        data["discoveries"] = {"scene-002": ["key"], "scene-003": ["key"]}
        data["qt_public_inventory_v1"] = {"key": "Brass key"}
        graph.write_text(json.dumps(data, indent=2) + "\n")
        contracts = project / ".qt/novelist/passage-contracts.json"
        contracts.parent.mkdir(parents=True, exist_ok=True)
        contracts.write_text(json.dumps({
            "schema": 1, "revision": 1,
            "scenes": {"scene-003": {"requires": ["key"]}},
        }, indent=2) + "\n")
        # The fixture's saved checkpoint predates these rule changes.
        (project / ".qt/reading-routes.json").unlink(missing_ok=True)
        return home
    # Exercise ordering and forward-compatible fields in the disposable graph.
    graph = project / graphpath
    data = json.loads(graph.read_bytes())
    data["future_graph"] = {"keep": True}
    data["choices"]["scene-002"][0]["future_choice"] = ["keep"]
    data["choices"]["scene-002"].append({"label": "Loop", "to": "scene-002"})
    if args.case == "inventory":
        data["choices"]["scene-002"][0]["label"] = "Collect"
        data["choices"]["scene-001"] = [
            {"label": "Leave", "to": "scene-002", "requires": ["beacon"], "rules": {"remove": ["beacon"]}}
        ]
        graph.write_text(json.dumps(data, indent=2) + "\n")
    elif args.case == "linear":
        graph.unlink()
    elif args.case == "dead-end":
        data["choices"]["scene-002"] = [{"label": "Return", "to": "scene-001"}]
        data.pop("endings", None)
        graph.write_text(json.dumps(data, indent=2) + "\n")
    elif args.case == "missing":
        data["choices"]["scene-002"] = [{"label": "Missing", "to": "gone"}]
        graph.write_text(json.dumps(data, indent=2) + "\n")
    else:
        graph.write_text(json.dumps(data, indent=2) + "\n")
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

    def find(label, right=False, zoom=False):
        image = sp.check_output(["import", "-display", display, "-window", hex(ui.win), "png:-"])
        if zoom:
            image = sp.check_output(["convert", "png:-", "-crop", "310x880+1010+0",
                                     "+repage", "-resize", "200%", "png:-"], input=image)
        data = sp.check_output(["tesseract", "stdin", "stdout", "--psm", "6" if zoom else "11", "tsv"],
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
                        if zoom:
                            matches.append((1010 + (x + width // 2) // 2, (y + height // 2) // 2))
                        elif not right or x > 1015:
                            matches.append((x + width // 2, y + height // 2))
        if not matches and args.case in ("counter", "storylet", "motif", "feelings") and right and not zoom:
            return find(label, True, True)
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

    before_preview = {p.relative_to(project): p.read_bytes() for p in project.rglob("*") if p.is_file()} if args.case else None
    editor["palette"](ui, "compose")
    click(1211, 66)
    if args.case in ("inventory", "ledger", "audit", "counter", "storylet", "motif", "feelings"):
        def locate(label):
            for _ in range(6):
                found = find(label, True)
                if found:
                    return found[0]
                scroll(5, 2)
            shot("missing-" + label.replace(" ", "-"))
            raise AssertionError("Missing " + label)

        def press(label):
            click(*locate(label))

    if args.case == "storylet":
        press("Branches")
        press("Load branches")
        time.sleep(.6)
        shot("loaded")
        press("Offer")
        shot("offer")
        press("Choose a scene")
        shot("choice")
        press("Landing")
        press("Reader choice")
        for ch in "explore":
            ui.key(ch)
        press("Opening")
        press("Lantern")
        locate("Add storylet")
        shot("preview")
        press("Add storylet")
        time.sleep(.8)
        shot("added")
        saved = graph.read_bytes()
        links = json.loads(saved)["choices"]
        left, right = [links[s][-1] for s in ["scene-001", "scene-002"]]
        assert left == right and left["label"] == "explore" and left["to"] == "scene-003"
        assert left["rules"]["grant"] == left["rules"]["forbids"] and len(left["rules"]["grant"]) == 1
        scroll(4, 18)
        press("Undo branch edit")
        time.sleep(.6)
        assert graph.read_bytes() == before_preview[graphpath]
        press("Redo branch edit")
        time.sleep(.6)
        assert graph.read_bytes() == saved
        press("Branches")
        scroll(4, 15)
    if args.case == "counter":
        press("Branches")
        press("Load branches")
        shot("loaded")
        press("Edit")
        shot("edit")
        press("Availability and consequences")
        press("Add counter")
        press("Counter name")
        for ch in "coins":
            ui.key(ch)
        locate("Save choice")
        shot("counter")
        press("Save choice")
        time.sleep(.6)
        shot("saved")
        choice = json.loads(graph.read_bytes())["choices"]["scene-001"][0]
        assert choice["rules"]["counter"] == {"id":"coins", "min":0, "max":9999, "add":1}, choice
        saved = graph.read_bytes()
        scroll(4, 18)
        press("Branches")
        scroll(4, 15)
    if args.case == "inventory":
        press("Branches")
        press("Load branches")
        shot("loaded")
        press("Reader inventory")
        shot("inventory")
        press("Choose discovery")
        shot("choices")
        press("beacon")
        shot("name")
        press("Brass key")
        for ch in "lantern":
            ui.key(ch)
        press("Save item")
        shot("saved")
        expected = json.loads(before_preview[graphpath])
        expected["qt_public_inventory_v1"] = {"beacon": "lantern"}
        assert json.loads(graph.read_bytes()) == expected
        scroll(4, 15)
        press("Undo branch edit")
        time.sleep(.6)
        assert graph.read_bytes() == before_preview[graphpath]
        press("Redo branch edit")
        time.sleep(.6)
        assert json.loads(graph.read_bytes()) == expected
        press("Branches")
        scroll(4, 15)
    button("Reader preview", True)
    shot("reader")
    if args.calibrate:
        raise SystemExit(0)
    button("Start preview", True)
    shot("start")
    if args.case == "inventory":
        def verify_held(name, held, visit):
            shot(name)
            png = sp.check_output(["convert", args.output / (name + ".png"), "-gravity", "East",
                                   "-crop", "302x880+0+0", "-resize", "200%", "png:-"])
            text = sp.check_output(["tesseract", "stdin", "stdout", "--psm", "6"], input=png,
                                   stderr=sp.DEVNULL).decode().lower()
            assert ("carrying" in text and "lantern" in text) if held else ("lantern" not in text), text
            assert f"visit {visit}" in text, text

        scroll(5, 3)
        verify_held("initial", False, 1)
        press("Collect")
        verify_held("carrying", True, 2)
        press("Leave")
        verify_held("left", False, 3)
        press("Collect")
        verify_held("again", True, 4)
        press("Back")
        verify_held("back", False, 3)
        press("Back")
        verify_held("back-again", True, 2)
        assert json.loads(graph.read_bytes()) == expected
        assert all((project / path).read_bytes() == content for path, content in before_preview.items() if path != graphpath)
        assert {p.relative_to(args.book): p.read_bytes() for p in args.book.rglob("*") if p.is_file()} == original_files
        assert not server.streams
        print("PASS: name item, undo and redo, acquire, lose, reacquire and Back on disposable Legacy Coast")
        raise SystemExit(0)
    if args.case == "storylet":
        scroll(5, 3)
        press("explore")
        press("Continue")
        XT.XTestFakeMotionEvent(ui.d, -1, 920, 470, 0)
        X.XFlush(ui.d)
        shot("used")
        assert find("Return", True) and not find("explore", True)
        press("Back")
        press("Back")
        press("Look")
        XT.XTestFakeMotionEvent(ui.d, -1, 920, 470, 0)
        X.XFlush(ui.d)
        shot("replayed")
        assert find("explore", True) and find("Return", True)
        assert graph.read_bytes() == saved
        assert all((project / path).read_bytes() == content for path, content in before_preview.items() if path != graphpath)
        assert {p.relative_to(args.book): p.read_bytes() for p in args.book.rglob("*") if p.is_file()} == original_files
        assert not server.streams
        print("PASS: two storylet offers, undo/redo, shared once, Back, no other book edits or requests")
        raise SystemExit(0)
    if args.case == "counter":
        scroll(5, 3)
        for visit, (label, can_spend) in enumerate([
                ("Collect", False), ("Collect", False), ("Spend", True), ("Back", False), ("Back", True), (None, False)
        ], 1):
            XT.XTestFakeMotionEvent(ui.d, -1, 920, 470, 0)
            X.XFlush(ui.d)
            shot("turn-" + str(visit))
            assert find("Collect", True) and find("Finish", True)
            assert bool(find("Spend", True)) == can_spend, visit
            if label:
                press(label)
        assert graph.read_bytes() == saved
        assert all((project / path).read_bytes() == content for path, content in before_preview.items() if path != graphpath)
        assert {p.relative_to(args.book): p.read_bytes() for p in args.book.rglob("*") if p.is_file()} == original_files
        assert not server.streams
        print("PASS: author coins +1, loop to two, spend, Back twice, no other book edits or requests")
        raise SystemExit(0)
    if args.case == "feelings":
        press("Look")
        press("Passage contract")
        press("Load passage contract")
        press("Character feelings")
        press("Add character")
        shot("entry")
        for label, text in [("Character name", "ada"), ("Expected on entry", "anxious"), ("Feeling on exit", "hopeful")]:
            x, y = locate(label)
            click(x, y + 24)
            for ch in text:
                ui.key(ch)
        locate("Save and check")
        shot("draft")
        press("Save and check")
        time.sleep(.8)
        shot("checked")
        contract = Path(".qt/novelist/passage-contracts.json")
        data = json.loads((project / contract).read_bytes())
        assert data["scenes"]["scene-002"]["emotions"] == [{"character":"ada","entry":"anxious","exit":"hopeful"}], data
        scroll(5, 2)
        shot("evidence")
        png = sp.check_output(["convert", args.output / "evidence.png", "-crop",
                               "310x880+1010+0", "+repage", "-resize", "200%", "png:-"])
        text = sp.check_output(["tesseract", "stdin", "stdout", "--psm", "6"], input=png,
                               stderr=sp.DEVNULL).decode().lower()
        assert all(part in text for part in ("anxious", "calm", "visit 1", "hopeful")), text
        assert all((project / path).read_bytes() == content for path, content in before_preview.items() if path != contract)
        assert {p.relative_to(args.book): p.read_bytes() for p in args.book.rglob("*") if p.is_file()} == original_files
        assert not server.streams
        print("PASS: saved private character expectations show prior visit and mismatch without a model call")
        raise SystemExit(0)
    if args.case == "motif":
        press("Playtests")
        press("Run playtests")
        time.sleep(.6)
        press("Find a motif")
        press("Repeated phrase")
        for ch in "tide":
            ui.key(ch)
        press("Find phrase")
        locate("Inspect visit")
        shot("first")
        press("Next")
        shot("second")
        press("Inspect visit")
        shot("inspected")
        def panel(name):
            image = sp.check_output(["convert", args.output / (name + ".png"), "-crop",
                                     "310x880+1010+0", "+repage", "-resize", "200%", "png:-"])
            return sp.check_output(["tesseract", "stdin", "stdout", "--psm", "6"],
                                   input=image, stderr=sp.DEVNULL).decode().lower()
        evidence = panel("second")
        assert "1374" in evidence and "1377" in evidence, evidence
        inspected = panel("inspected")
        assert "at dusk" in inspected and "previous text" in inspected, inspected
        assert {p.relative_to(project): p.read_bytes() for p in project.rglob("*") if p.is_file()} == before_preview
        assert {p.relative_to(args.book): p.read_bytes() for p in args.book.rglob("*") if p.is_file()} == original_files
        assert not server.streams
        print("PASS: exact Unicode motif, second result on later text page, no writes or requests")
        raise SystemExit(0)
    if args.case == "audit":
        press("Playtests")
        press("Run playtests")
        time.sleep(.8)
        shot("report")
        press("Scene arrivals")
        locate("How to reach it")
        scroll(5, 1)
        shot("audit")
        png = sp.check_output(["convert", args.output / "audit.png", "-gravity", "East",
                               "-crop", "302x880+0+0", "-resize", "200%", "png:-"])
        text = sp.check_output(["tesseract", "stdin", "stdout", "--psm", "6"], input=png,
                               stderr=sp.DEVNULL).decode().lower()
        assert all(part in text for part in ("landing", "brass key", "detour")), text
        assert "canary" not in text
        assert {p.relative_to(project): p.read_bytes() for p in project.rglob("*") if p.is_file()} == before_preview
        assert {p.relative_to(args.book): p.read_bytes() for p in args.book.rglob("*") if p.is_file()} == original_files
        assert not server.streams
        print("PASS: unsampled Detour fails Landing entry rule, no project writes or requests")
        raise SystemExit(0)
    if args.case == "ledger":
        press("List routes")
        press("Look")
        press("Continue")
        shot("landing")
        press("Compare paths")
        press("Story Memory")
        shot("opt-in")
        press("Check memory with short")
        time.sleep(.6)
        locate("Current only")
        shot("comparison")
        png = sp.check_output(["convert", args.output / "comparison.png", "-gravity", "East",
                               "-crop", "302x880+0+0", "-resize", "200%", "png:-"])
        text = sp.check_output(["tesseract", "stdin", "stdout", "--psm", "6"], input=png,
                               stderr=sp.DEVNULL).decode().lower()
        assert all(part in text for part in ("current only", "lantern", "burning", "source visit 2", "revealed at 2")), text
        assert "private plan" not in text and "canary" not in text
        assert {p.relative_to(project): p.read_bytes() for p in project.rglob("*") if p.is_file()} == before_preview
        assert {p.relative_to(args.book): p.read_bytes() for p in args.book.rglob("*") if p.is_file()} == original_files
        assert not server.streams
        print("PASS: approved reader memory on the witnessed path only, no project writes or requests")
        raise SystemExit(0)
    if args.case:
        shot("case-start")
        scroll(5, 3)
        shot("case-controls")
        if args.case == "dead-end":
            button("Return", True, index=-1)
            shot("case-result")
        elif args.case == "linear":
            button("Continue", True)
            shot("case-result")
        else:
            button("Missing", True)
            shot("case-result")
        image = args.output / "case-result.png"
        text = sp.check_output(["tesseract", image, "stdout", "--psm", "6"], text=True, stderr=sp.DEVNULL).lower()
        expected = {"linear": ("visit 2", "opening"), "dead-end": ("visit 2", "no onward choices"), "missing": ("visit 2", "missing scene", "gone")}[args.case]
        assert all(word in text for word in expected), text
        assert {p.relative_to(project): p.read_bytes() for p in project.rglob("*") if p.is_file()} == before_preview
        assert {p.relative_to(args.book): p.read_bytes() for p in args.book.rglob("*") if p.is_file()} == original_files
        print(f"PASS {args.case} reader preview, no project writes")
        raise SystemExit(0)
    if args.outcomes:
        # The disposable graph adds a Loop edge to the entry. The historical
        # outcome follows the original Return → Opening edge.
        click(1070, 747)
        shot("outcome-original")
        scroll(5, 4)
        shot("outcome-controls")
        matches = find("Route name", True)
        assert matches, "Missing route-name field"
        click(*matches[-1])
        for key in "historical":
            ui.key(key)
        button("Save route", True)
        shot("outcome-saved")
        button("Export this route", True)
        time.sleep(1.5)
        historical = (project / "route.md").read_bytes()
        button("Restart preview", True)
        button("List routes", True)
        shot("outcome-list")
        click(1100, 328)
        shot("outcome-resumed")
        button("Back", True)
        shot("outcome-back")
        button("Loop", True)
        shot("outcome-current")
        scroll(5, 4)
        shot("outcome-current-controls")
        # The existing export destination is protected. Choose a new path.
        matches = find("route.md", True)
        if matches:
            click(*matches[-1])
        else:
            click(1100, 565)
        ui.key("a", "Control_L")
        for key in "current":
            ui.key(key)
        ui.key("period")
        ui.key("m")
        ui.key("d")
        button("Export this route", True)
        time.sleep(1.5)
        current = (project / "current.md").read_bytes()
        book = json.loads((project / "novel.json").read_text())
        scenes = {s["id"]: s for s in book["scenes"]}
        def expected(ids):
            text = "# " + book["title"] + "\n"
            if book["author"]:
                text += "\n" + book["author"] + "\n"
            for scene in ids:
                text += "\n## " + scenes[scene]["title"] + "\n\n"
                text += (project / "manuscript" / (scene + ".md")).read_text() + "\n"
            return text.encode()
        assert historical == expected(["scene-002", "scene-001"]), historical
        assert current == expected(["scene-002", "scene-002"]), current
        assert (project / "route.md").read_bytes() == historical
        assert "historical" in (project / ".qt/reading-routes.json").read_text()
        assert {p.relative_to(args.book): p.read_bytes() for p in args.book.rglob("*") if p.is_file()} == original_files
        (args.output / "historical.md").write_bytes(historical)
        (args.output / "current.md").write_bytes(current)
        print("PASS saved historical outcome and distinct current-route exports, exact bytes")
        raise SystemExit(0)
    click(1070, 779)
    shot("loop-one")
    click(1070, 779)
    shot("loop-two")
    button("Back", True)
    shot("back")
    click(1070, 779)
    scroll(5, 4)
    shot("route-controls")
    click(1100, 520)
    for key in "looproute": ui.key(key)
    button("Save route", True)
    shot("saved")
    route_file = project / ".qt/reading-routes.json"
    route_bytes = route_file.read_bytes()
    button("Restart preview", True)
    shot("restart")
    button("List routes", True)
    shot("routes")
    click(1100, 328)
    shot("resumed")
    button("Back", True)
    shot("resumed-back")
    data = json.loads(graph.read_bytes())
    data["choices"]["scene-002"][1]["label"] = "Changed loop"
    graph.write_text(json.dumps(data, indent=2) + "\n")
    click(1100, 570)
    shot("stale")
    def words(name):
        crop = args.output / (name + "-crop.png")
        sp.run(["convert", args.output / (name + ".png"), "-crop", "300x740+1015+90", "-resize", "200%", crop], check=True)
        return sp.check_output(["tesseract", crop, "stdout", "--psm", "6"], text=True, stderr=sp.DEVNULL).lower()
    for name, visit in [("start", 1), ("loop-one", 2), ("loop-two", 3), ("back", 2), ("restart", 1), ("resumed", 3), ("resumed-back", 2)]:
        text = words(name)
        assert f"visit {visit}" in text, (name, text)
    stale = words("stale")
    assert "stale route" in stale and "visit 2" in stale, stale
    assert route_file.read_bytes() == route_bytes
    assert {p.relative_to(args.book): p.read_bytes() for p in args.book.rglob("*") if p.is_file()} == original_files
    print("PASS preview entry, repeated loop, Back, restart, named route resume and stale graph refusal")
    # A second labelled edge to the same scene is an unrelated addition.
    data["choices"]["scene-002"][1]["label"] = "Loop"
    data["choices"]["scene-002"].append({"label": "Drift", "to": "scene-002"})
    graph.write_text(json.dumps(data, indent=2) + "\n")
    os.kill(server.app_pid, 15)
    time.sleep(1)
    env = dict(HOME=str(root), PATH=os.environ["PATH"], DISPLAY=display,
               QT_CODING_AGENT_DIR=str(root / "qt"), XDG_RUNTIME_DIR=str(root), WGPU_BACKEND="vulkan")
    with child([args.binary.resolve(), "--cwd", project, "--no-extensions"], env=env, cwd=root) as app:
        ui = Desktop(ui.d, window(display, app))
        time.sleep(1)
        editor["palette"](ui, "compose")
        click(1211, 66)
        if not find("Reader preview", True): scroll(5, 5)
        button("Reader preview", True)
        shot("relaunch-reader")
        button("List routes", True)
        shot("relaunch-routes")
        click(1100, 650)
        shot("relaunch-resumed")
        scroll(5, 4)
        shot("relaunch-choices")
        assert "visit 3" in words("relaunch-resumed"), words("relaunch-resumed")
        click(1068, 370)
        shot("relaunch-back")
        button("Drift", True)
        shot("distinct-route")
        assert "visit 3" in words("distinct-route"), words("distinct-route")
        shot("distinct-before-save")
        scroll(5, 3)
        shot("distinct-controls")
        click(1090, 547)
        for key in "driftroute": ui.key(key)
        button("Save route", True)
        shot("distinct-saved")
        routes = route_file.read_text()
        assert "looproute" in routes and "driftroute" in routes and "Drift" in routes and "Loop" in routes, routes
        assert {p.relative_to(args.book): p.read_bytes() for p in args.book.rglob("*") if p.is_file()} == original_files
        print("PASS full app restart, saved loop route and different same-scene choice")
