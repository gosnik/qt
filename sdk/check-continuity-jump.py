#!/usr/bin/env python3
"""Private Xvfb continuity source-jump gate."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import runpy
import shutil
import subprocess as sp
import sys
import time
from qt_xvfb import X, XT

p = argparse.ArgumentParser(description=__doc__)
p.add_argument("binary", type=Path)
p.add_argument("output", type=Path)
p.add_argument("cli", type=Path)
p.add_argument("--combined", action="store_true")
p.add_argument("--calibrate", action="store_true")
p.add_argument("--first", nargs=2, type=int, default=(1080, 562))
p.add_argument("--second", nargs=2, type=int, default=(1080, 618))
args = p.parse_args()
args.output.mkdir(parents=True, exist_ok=True)
editor = runpy.run_path(str(Path(__file__).with_name("measure-editor.py")))
fixture = editor["desktop"].__wrapped__.__globals__["fixture"]


def setup(root, port, source):
    home = fixture(root, port, source)
    project = root / "project-first"
    shutil.copytree("target/redesign/project-first", project, dirs_exist_ok=True)
    text = (project / "Breakwater.md").read_text()
    scene = json.loads((project / "novel.json").read_text())["scenes"][0]
    revision = hashlib.sha256(text.encode()).hexdigest()
    events = []
    def event(action):
        events.append(dict(actor="author", time="2026-12-30T00:00:00Z", action=action))
    previous = None
    for word, value in [("Astra", "Astra"), ("lantern", "Someone else")]:
        start = text.index(word)
        change = dict(property="Lantern holder", value=value, day=scene["day"],
                      audience="Reader", scene=scene["id"], span=[start, start+len(word)],
                      revision=revision, reveal=scene["id"])
        ident = len(events) + 1
        event({"Stage": dict(change=change, previous=previous, source_position=0,
                             source_day=scene["day"], reveal_position=0,
                             reveal_day=scene["day"], reveal_revision=revision)})
        event({"Decide": dict(id=ident, status="Approved")})
        previous = ident
    ledger = project / ".qt/novelist/story-ledger.json"
    ledger.parent.mkdir(parents=True, exist_ok=True)
    ledger.write_text(json.dumps(dict(schema=1, events=events)))
    env = dict(HOME=str(root), QT_CODING_AGENT_DIR=str(home), PATH=os.environ["PATH"])
    def wb(*cmd):
        return sp.check_output([args.cli.resolve(), "workbench", *cmd], cwd=project,
                               env=env, text=True).strip()
    package = root / "novelist.wspkg"
    pin = wb("pack", Path("examples/workbenches/novelist").resolve(), package)
    wb("install", package, pin)
    wb("enable", pin)
    wb("activate", pin, "graph.story.read", "layout.compose", "manuscript.ui")
    return home


editor["desktop"].__wrapped__.__globals__["fixture"] = setup
if args.combined:
    from qt_diagnostics import Diagnostics
    checks = Diagnostics()
    editor["Stream"].do_POST = lambda handler: checks.respond(handler)
with editor["desktop"](args.binary.resolve(), 60) as (ui, display, _, root):
    def shot(name):
        time.sleep(.7)
        sp.run(["import", "-display", display, "-window", hex(ui.win),
                args.output / (name + ".png")], check=True)
    editor["palette"](ui, "Breakwater")
    editor["palette"](ui, "compose")
    if args.combined:
        checks.wording(ui, display, editor["palette"], shot)
    editor["palette"](ui, [*"story", "space", *"memory"])
    shot("memory")
    # Expand the author-review section and load state changes.
    ui.click(1050, 291)  # Reader
    time.sleep(.4)
    ui.click(1110, 378)
    shot("ledger")
    ui.click(1100, 452)
    shot("loaded")
    if args.calibrate:
        sys.exit(0)
    def copy():
        code = X.XKeysymToKeycode(ui.d, X.XStringToKeysym(b"Control_L"))
        XT.XTestFakeKeyEvent(ui.d, code, 1, 0)
        X.XFlush(ui.d)
        time.sleep(.15)
        ui.key("c")
        time.sleep(.2)
        XT.XTestFakeKeyEvent(ui.d, code, 0, 0)
        X.XFlush(ui.d)
        time.sleep(.35)
        return sp.check_output([sys.executable, "-c",
            "import tkinter as t,sys; r=t.Tk(); r.withdraw(); sys.stdout.buffer.write(r.clipboard_get().encode())"],
            env=dict(os.environ, DISPLAY=display), timeout=3).decode()
    for coords, expected in ((args.first, "Astra"), (args.second, "lantern")):
        ui.click(*coords)
        shot(expected)
        assert copy() == expected
    ledger = root / "project-first/.qt/novelist/story-ledger.json"
    if args.combined:
        before = ledger.read_bytes()
        checks.advice(ui, display, shot)
        assert ledger.read_bytes() == before
        assert (root / "project-first/Breakwater.md").read_bytes() == Path("target/redesign/project-first/Breakwater.md").read_bytes()
        print("PASS wording, approved evidence and reviewed editorial advice in one scene")
        sys.exit(0)
    data = json.loads(ledger.read_text())
    data["events"].append(dict(actor="author", time="2026-12-30T00:00:01Z",
                               action={"Decide": {"id": 1, "status": "Pending"}}))
    ledger.write_text(json.dumps(data))
    ui.click(*args.first)
    shot("stale")
    words = sp.check_output(["tesseract", args.output / "stale.png", "stdout", "--psm", "11"],
                            text=True, stderr=sp.DEVNULL).lower()
    assert "evidence changed" in words, words
    assert (root / "project-first/Breakwater.md").read_bytes() == Path("target/redesign/project-first/Breakwater.md").read_bytes()
    print("PASS continuity source jumps")
