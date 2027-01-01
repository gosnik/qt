#!/usr/bin/env python3
"""Private Xvfb project layout isolation and redocking gate."""
import argparse
import ctypes
import json
import os
from pathlib import Path
import runpy
import subprocess as sp
import tempfile
import time

from qt_xvfb import Desktop, X, XT, child, fingerprint, private_display, window


def check(binary, out, compose=False, cli=None):
    out.mkdir(parents=True, exist_ok=True)
    editor = runpy.run_path(str(Path(__file__).with_name("measure-editor.py")))
    with tempfile.TemporaryDirectory(prefix="qt-redock-") as tmp, private_display(60) as (display, d):
        root = Path(tmp)
        home = root / "agent"
        home.mkdir()
        a, b = root / "project-first", root / "project-second"
        a.mkdir()
        b.mkdir()
        (a / "Harbor.md").write_text("# Harbor\n\nQuiet crossing.\n")
        (b / "Fog.md").write_text("# Fog\n")
        env = dict(HOME=tmp, PATH=os.environ["PATH"], DISPLAY=display, QT_CODING_AGENT_DIR=str(home),
                   XDG_RUNTIME_DIR=tmp, WGPU_BACKEND="vulkan", PI_OFFLINE="1")
        if compose:
            assert cli is not None, "--compose requires --cli"
            def workbench(*args):
                return sp.check_output([cli, "workbench", *args], cwd=a, env=env, text=True).strip()
            package = root / "novelist.wspkg"
            pin = workbench("pack", Path("examples/workbenches/novelist").resolve(), package)
            workbench("install", package, pin)
            workbench("enable", pin)
            workbench("activate", pin, "graph.story.read", "layout.compose", "manuscript.ui")
        def layouts():
            return {p.name: json.loads(p.read_text()) for p in (home / "layouts/egui").glob("*.json")}
        def shot(ui, name):
            time.sleep(.8)
            sp.run(["import", "-display", display, "-window", hex(ui.win), out / (name + ".png")], check=True)
        def drag(x, y, xx, yy):
            XT.XTestFakeMotionEvent(d, -1, x, y, 0)
            X.XFlush(d)
            time.sleep(.2)
            XT.XTestFakeButtonEvent(d, 1, 1, 0)
            X.XFlush(d)
            time.sleep(.2)
            for n in range(1, 21):
                XT.XTestFakeMotionEvent(d, -1, x+(xx-x)*n//20, y+(yy-y)*n//20, 0)
                X.XFlush(d)
                time.sleep(.035)
            time.sleep(.4)
            XT.XTestFakeButtonEvent(d, 1, 0, 0)
            X.XFlush(d)
            time.sleep(.8)
        def run_project(project, label, work):
            with child([binary, "--cwd", project, "--no-extensions"], cwd=project, env=env) as app:
                if project == a:
                    win = window(display, app)
                else:
                    import re
                    for _ in range(160):
                        tree = sp.check_output(["xwininfo", "-display", display, "-root", "-tree"], text=True)
                        match = re.search(r'(0x[0-9a-f]+) "qt[^"\n]*project-second', tree)
                        if match:
                            win = int(match[1], 16)
                            break
                        if app.poll() is not None:
                            raise RuntimeError("App exited")
                        time.sleep(.1)
                    else:
                        raise RuntimeError("Second project window missing")
                ui = Desktop(d, win)
                time.sleep(2)
                work(ui)
                ui.key("F4", "Alt_L")
                time.sleep(2)
        def first(ui):
            if compose:
                ui.key("k", "Control_L")
                time.sleep(.6)
                for key in "compose":
                    ui.key(key)
                    time.sleep(.04)
                shot(ui, "compose-picker")
                # The first result is the explicit Compose layout command.
                ui.key("Return")
                time.sleep(1)
            ui.click(75, 270 if compose else 216)
            time.sleep(1)
            shot(ui, "debug-open")
            ui.click(400, 200)
            time.sleep(1)
            ui.key("Home", "Control_L")
            time.sleep(.3)
            ui.key("x")
            time.sleep(.3)
            ui.key("s", "Control_L")
            time.sleep(1)
            assert (a / "Harbor.md").read_text() == "# xHarbor\n\nQuiet crossing.\n"
            shot(ui, "a-before")
            if compose:
                before = layouts()
                assert len(before) == 1 and next(iter(before.values()))["selected"] == "Write", before
                (out / "a-before-layout.json").write_text(json.dumps(before, indent=2))
            drag(1080 if compose else 1000, 66, 330 if compose else 300, 66)
            shot(ui, "a-docked")
            drag(254 if compose else 270, 400, 340, 400)
            shot(ui, "a-resized")
        run_project(a, "a", first)
        saved_a = layouts()
        assert len(saved_a) == 1, saved_a.keys()
        def leaves(obj):
            if isinstance(obj, dict):
                if "tabs" in obj:
                    yield obj["tabs"]
                for value in obj.values():
                    yield from leaves(value)
            elif isinstance(obj, list):
                for value in obj:
                    yield from leaves(value)
        data = next(iter(saved_a.values()))
        preset = "Write" if compose else "Develop"
        assert data["selected"] == preset, data["selected"]
        tree = data["trees"][preset]
        assert any("Assistant" in tabs and "Editor" in tabs for tabs in leaves(tree)), "Assistant did not dock with editor"
        if compose:
            def fractions(obj):
                if isinstance(obj, dict):
                    for key, value in obj.items():
                        if key in ("Horizontal", "Vertical") and isinstance(value, dict) and "fraction" in value:
                            yield value["fraction"]
                        yield from fractions(value)
                elif isinstance(obj, list):
                    for value in obj:
                        yield from fractions(value)
            before = json.loads((out / "a-before-layout.json").read_text())
            old = next(iter(before.values()))["trees"]["Write"]
            assert list(fractions(old)) != list(fractions(tree)), "Write split fraction did not change"
        (out / "a-layout.json").write_text(json.dumps(saved_a, indent=2))
        run_project(b, "b", lambda ui: shot(ui, "b"))
        saved_b = layouts()
        assert len(saved_b) == 2
        assert all(saved_b[k] == v for k, v in saved_a.items()), "B changed A layout"
        def reset(ui):
            if compose:
                reopened = next(v for k, v in layouts().items() if k in saved_a)
                assert reopened["selected"] == "Write", reopened["selected"]
                assert list(fractions(reopened["trees"]["Write"])) == list(fractions(tree)), "Write split not restored"
                assert any("Assistant" in tabs and "Editor" in tabs
                           for tabs in leaves(reopened["trees"]["Write"])), "Write docking not restored"
            shot(ui, "a-reopened")
            ui.click(1260, 25)
            shot(ui, "layout-menu")
            import csv, io
            data = sp.check_output(["tesseract", out / "layout-menu.png", "stdout", "--psm", "11", "tsv"],
                                   text=True, stderr=sp.DEVNULL)
            rows = list(csv.DictReader(io.StringIO(data), delimiter="\t"))
            reset_row = next(r for r in rows if r["text"].lower() == "reset")
            ui.click(int(reset_row["left"]) + 15, int(reset_row["top"]) + 7)
            shot(ui, "a-reset")
        run_project(a, "reopen", reset)
        reset_layout = layouts()
        changed = [k for k in saved_a if reset_layout[k] != saved_a[k]]
        assert changed, "Reset did not change A layout"
        assert all(reset_layout[k] == v for k, v in saved_b.items() if k not in saved_a), "Reset changed B"
        run_project(a, "restart", lambda ui: shot(ui, "a-reset-restarted"))
        if compose:
            restarted = next(v for k, v in layouts().items() if k in saved_a)
            reset = next(v for k, v in reset_layout.items() if k in saved_a)
            assert restarted["selected"] == "Write"
            assert list(fractions(restarted["trees"]["Write"])) == list(fractions(reset["trees"]["Write"])), "Reset split not restored"
        assert (a / "Harbor.md").read_text() == "# xHarbor\n\nQuiet crossing.\n"
        assert (b / "Fog.md").read_text() == "# Fog\n"
        (out / "layouts.json").write_text(json.dumps(layouts(), indent=2))
        print("Layout snapshots saved; inspect dock and reopen screenshots", fingerprint(binary))


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("binary", type=Path)
    p.add_argument("output", type=Path)
    p.add_argument("--compose", action="store_true", help="Exercise the Compose (Write) preset")
    p.add_argument("--cli", type=Path, help="qt-cli used to activate Novelist for Compose")
    a = p.parse_args()
    check(a.binary.resolve(strict=True), a.output.resolve(), a.compose,
          a.cli.resolve(strict=True) if a.cli else None)
