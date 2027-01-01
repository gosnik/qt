#!/usr/bin/env python3
"""Private Xvfb gate for Develop split, edge docking and project drafts."""
import argparse
import ctypes as C
import json
import os
from pathlib import Path
import runpy
import subprocess as sp
import tempfile
import time

from qt_novelist import copy
from qt_xvfb import Desktop, X, XT, child, fingerprint, private_display, window

p = argparse.ArgumentParser(description=__doc__)
p.add_argument("binary", type=Path)
p.add_argument("output", type=Path)
args = p.parse_args()
binary = args.binary.resolve(strict=True)
out = args.output.resolve()
out.mkdir(parents=True, exist_ok=True)
editor = runpy.run_path(str(Path(__file__).with_name("measure-editor.py")))

with tempfile.TemporaryDirectory(prefix="qt-ide-dock-") as tmp, private_display(60) as (display, d):
    root = Path(tmp)
    home, first, second = (root / name for name in ("agent", "project-first", "project-second"))
    for path in (home, first, second):
        path.mkdir()
    (home / "projects.json").write_text(json.dumps({"projects": [{"path": str(p)} for p in (first, second)]}))
    source = "pub fn harbor() -> u32 { 42 }\n"
    (first / "Harbor.rs").write_text(source)
    for i in range(100):
        (first / f"file-{i:03}.rs").write_text(f"pub fn file_{i:03}() {{}}\n")
    (second / "Fog.rs").write_text("pub fn fog() {}\n")
    env = dict(HOME=tmp, PATH=os.environ["PATH"], DISPLAY=display, QT_CODING_AGENT_DIR=str(home),
               XDG_RUNTIME_DIR=tmp, WGPU_BACKEND="vulkan", PI_OFFLINE="1")
    with child([binary, "--cwd", first, "--no-extensions"], cwd=first, env=env) as app:
        ui = Desktop(d, window(display, app))
        time.sleep(2)
        def shot(name):
            time.sleep(.8)
            path = out / (name + ".png")
            sp.run(["import", "-display", display, "-window", hex(ui.win), path], check=True)
            return path
        def click(x, y):
            ui.click(x, y)
            time.sleep(.6)
        def resize(w):
            X.XResizeWindow.argtypes = [C.c_void_p, C.c_ulong, C.c_uint, C.c_uint]
            X.XResizeWindow(d, ui.win, w, 880)
            X.XFlush(d)
            time.sleep(1.5)
        def drag(x, y, xx, yy):
            XT.XTestFakeMotionEvent(d, -1, x, y, 0)
            X.XFlush(d)
            time.sleep(.2)
            XT.XTestFakeButtonEvent(d, 1, 1, 0)
            X.XFlush(d)
            time.sleep(.2)
            for i in range(1, 26):
                XT.XTestFakeMotionEvent(d, -1, x + (xx-x)*i//25, y + (yy-y)*i//25, 0)
                X.XFlush(d)
                time.sleep(.025)
            time.sleep(.5)
            XT.XTestFakeButtonEvent(d, 1, 0, 0)
            X.XFlush(d)
            time.sleep(1)
        def layouts():
            return {p.name: json.loads(p.read_text()) for p in (home / "layouts/egui").glob("*.json")}
        def chord(key):
            ctrl = X.XKeysymToKeycode(d, X.XStringToKeysym(b"Control_L"))
            XT.XTestFakeKeyEvent(d, ctrl, 1, 0)
            X.XFlush(d)
            time.sleep(.15)
            ui.key(key)
            time.sleep(.2)
            XT.XTestFakeKeyEvent(d, ctrl, 0, 0)
            X.XFlush(d)
            time.sleep(.2)

        def type_text(text):
            for key in text:
                ui.key("space" if key == " " else key)
                time.sleep(.04)
            time.sleep(.5)

        def text_at(path):
            return sp.check_output(["tesseract", path, "stdout", "--psm", "11"],
                                   text=True, stderr=sp.DEVNULL).lower()

        editor["palette"](ui, "Harbor")
        wide = shot("01-wide")
        assert "harbor.rs" in text_at(wide)
        resize(940)
        middle = shot("02-intermediate")
        assert "harbor.rs" in text_at(middle)
        resize(760)
        minimum = shot("03-minimum")
        assert "harbor.rs" in text_at(minimum)
        # Scroll the navigator while leaving the editor visible.
        XT.XTestFakeMotionEvent(d, -1, 90, 700, 0)
        X.XFlush(d)
        for _ in range(12):
            XT.XTestFakeButtonEvent(d, 5, 1, 0)
            XT.XTestFakeButtonEvent(d, 5, 0, 0)
            X.XFlush(d)
            time.sleep(.07)
        scrolled = shot("03b-navigator-scroll")
        assert "file-0" in text_at(scrolled), text_at(scrolled)
        resize(1320)
        click(500, 250)
        ui.key("Home", "Control_L")
        time.sleep(.4)
        ui.key("x")
        time.sleep(.6)
        click(1036, 105)  # Companion Chat
        click(1039, 749)
        type_text("draft beacon")
        shot("04-draft")
        chord("a")
        assert copy(ui, display) == "draft beacon"
        ui.key("End")
        time.sleep(.4)
        # Switch projects in the same process. Menu shows both project names.
        click(160, 22)
        menu = shot("05-project-menu")
        assert "project-second" in text_at(menu)
        click(190, 244)
        switched = shot("06-project-b")
        assert "project-second" in text_at(switched)
        click(160, 22)
        shot("07-return-menu")
        click(190, 217)
        returned = shot("08-return-a")
        assert "projectfirst" in "".join(c for c in text_at(returned) if c.isalnum()), text_at(returned)
        # The active project's chat draft and unsaved source both survive.
        click(1036, 105)
        click(1039, 749)
        chord("a")
        assert copy(ui, display) == "draft beacon"
        ui.key("End")
        time.sleep(.3)
        click(500, 250)
        chord("a")
        assert copy(ui, display) == "x" + source
        ui.key("Home", "Control_L")
        time.sleep(.3)
        before_dock = layouts()
        # Move all tabs into the central leaf first. Splitting the single
        # remaining leaf below Editor creates a root-level Agent row.
        drag(70, 66, 597, 446)  # Navigator into Editor's tab group
        shot("09-group-navigator")
        drag(70, 66, 597, 446)  # Remaining Threads tab into that group
        shot("10-group-threads")
        drag(900, 66, 415, 446)  # Companion into Editor's tab group
        shot("11-group-companion")
        def tab_point(label, image):
            import csv, io
            rows = csv.DictReader(io.StringIO(sp.check_output(
                ["tesseract", image, "stdout", "--psm", "11", "tsv"],
                text=True, stderr=sp.DEVNULL)), delimiter="\t")
            for row in rows:
                if row["text"].lower() == label.lower() and 54 <= int(row["top"]) <= 78:
                    return (int(row["left"]) + int(row["width"]) // 2,
                            int(row["top"]) + int(row["height"]) // 2)
            raise AssertionError("Missing tab " + label)
        group = out / "11-group-companion.png"
        companion = tab_point("Companion", group)
        drag(*companion, 660, 556)
        shot("12-agent-bottom")
        grouped = out / "12-agent-bottom.png"
        navigator = tab_point("Navigator", grouped)
        drag(*navigator, 550, 248)  # Navigator to the upper leaf's left split
        shot("13-upper-navigation")
        # Select the actual editor tab and Chat in the lower full-width leaf.
        click(715, 66)
        click(110, 506)
        click(300, 749)
        chord("a")
        assert copy(ui, display) == "draft beacon"
        ui.key("End")
        time.sleep(.3)
        drag(660, 250, 350, 250)  # Upper Files/Editor divider
        drag(600, 446, 600, 520)  # Full-width lower Agent divider
        arranged = shot("14-full-width")
        assert "harbor.rs" in text_at(arranged)
        time.sleep(2)
        saved = layouts()
        changed = [k for k in saved if saved[k] != before_dock.get(k)]
        assert len(changed) == 1, changed
        nodes = saved[changed[0]]["trees"]["Develop"]["surfaces"][0]["Main"]["nodes"]
        assert "Vertical" in nodes[0] and "Horizontal" in nodes[1], nodes
        assert nodes[2]["Leaf"]["tabs"] == ["Assistant"], nodes
        assert nodes[3]["Leaf"]["tabs"] == ["Explorer"], nodes
        assert "Editor" in nodes[4]["Leaf"]["tabs"], nodes
        assert .1 < nodes[1]["Horizontal"]["fraction"] < .5
        assert .5 < nodes[0]["Vertical"]["fraction"] < .8
        assert len(saved[changed[0]]["trees"]["Develop"]["surfaces"]) == 1
        (out / "layouts.json").write_text(json.dumps(saved, indent=2))
        assert (first / "Harbor.rs").read_text() == source
        assert (second / "Fog.rs").read_text() == "pub fn fog() {}\n"
    # Relaunch the same project and verify the saved dock tree and visible
    # full-width lower pane after a process restart.
    with child([binary, "--cwd", first, "--no-extensions"], cwd=first, env=env) as app:
        ui = Desktop(d, window(display, app))
        time.sleep(2)
        restarted = shot("15-restarted")
        restored = layouts()[changed[0]]["trees"]["Develop"]["surfaces"]
        assert restored == saved[changed[0]]["trees"]["Develop"]["surfaces"]
        visible = text_at(restarted)
        assert all(label in visible for label in ("companion", "navigator", "editor", "harbor.rs")), visible
    assert (first / "Harbor.rs").read_text() == source
print("PASS full-width lower Agent, project switch and restart", fingerprint(binary))
