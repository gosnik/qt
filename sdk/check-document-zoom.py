#!/usr/bin/env python3
"""Check per-document wheel zoom with isolated Xvfb and typed activities."""
import argparse
import csv
import io
import json
import os
from pathlib import Path
import subprocess as sp
import sys
import tempfile
import time

from qt_xvfb import Desktop, X, XT, child, fingerprint, private_display, window


def check(binary, cli, output):
    output.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="qt-doc-zoom-") as tmp, private_display(60) as (display, d):
        root = Path(tmp)
        home, project = root / "agent", root / "project-first"
        home.mkdir()
        project.mkdir()
        rust, prose = project / "beacon.rs", project / "Harbor.md"
        rust.write_text("pub fn beaconmarker() { }\n")
        prose.write_text("# Harbor\n\nHarbormarker crosses the quiet bay.\n")
        original = {p: p.read_bytes() for p in (rust, prose)}
        env = dict(HOME=tmp, PATH=os.environ["PATH"], QT_CODING_AGENT_DIR=str(home),
                   DISPLAY=display, XDG_RUNTIME_DIR=tmp, WGPU_BACKEND="vulkan")
        for name, grants in [("novelist", ["graph.story.read", "layout.compose", "manuscript.ui"]),
                             ("development", ["graph.calls.read", "layout.compose"])]:
            def workbench(*args):
                return sp.check_output([cli, "workbench", *args], cwd=project, env=env, text=True).strip()
            package = root / (name + ".wspkg")
            pin = workbench("pack", Path("examples/workbenches", name).resolve(), package)
            workbench("install", package, pin)
            workbench("enable", pin)
            workbench("activate", pin, *grants)

        with (output / "app.log").open("w") as log, child(
            [binary, "--cwd", project, "--no-extensions"], cwd=project, env=env, stderr=log
        ) as app:
            win = window(display, app)
            ui = Desktop(d, win)
            time.sleep(2)
            def shot(label):
                time.sleep(.9)
                path = output / (label + ".png")
                sp.run(["import", "-display", display, "-window", hex(win), path], check=True)
                return path

            def rows(path):
                data = sp.check_output(["tesseract", path, "stdout", "--psm", "11", "tsv"],
                                       text=True, stderr=sp.DEVNULL)
                return [r for r in csv.DictReader(io.StringIO(data), delimiter="\t") if r["text"].strip()]

            def open_file(path, label):
                norm = lambda s: "".join(c for c in s.lower() if c.isalnum())
                matches = [r for r in rows(path) if int(r["left"]) < 270 and norm(r["text"]) == norm(label)]
                assert matches, (path, label)
                r = matches[0]
                ui.click(int(r["left"]) + int(r["width"]) // 2, int(r["top"]) + int(r["height"]) // 2)

            def measure(path, marker, focused=False):
                matches = [r for r in rows(path) if marker in r["text"].lower()
                           and (10 if focused else 280) < int(r["left"]) < (1300 if focused else 925)
                           and (110 if focused else 170) < int(r["top"]) < 700]
                assert matches, (path, marker)
                return max(int(r["height"]) for r in matches)

            def shell(path):
                # Project, breadcrumb and the surrounding header must retain their scale.
                return sp.check_output(["convert", path, "-crop", "550x40+0+0", "+repage", "rgb:-"])

            def wheel(modified, point=(520, 260)):
                XT.XTestFakeMotionEvent(d, -1, *point, 0)
                ctrl = X.XKeysymToKeycode(d, X.XStringToKeysym(b"Control_L"))
                if modified:
                    XT.XTestFakeKeyEvent(d, ctrl, 1, 0)
                for _ in range(4):
                    for down in (1, 0):
                        XT.XTestFakeButtonEvent(d, 4, down, 0)
                    X.XFlush(d)
                    time.sleep(.14)
                if modified:
                    XT.XTestFakeKeyEvent(d, ctrl, 0, 0)
                X.XFlush(d)

            def control(key, shift=False):
                ctrl = X.XKeysymToKeycode(d, X.XStringToKeysym(b"Control_L"))
                XT.XTestFakeKeyEvent(d, ctrl, 1, 0)
                X.XFlush(d)
                time.sleep(.12)
                ui.key(key, "Shift_L" if shift else None)
                time.sleep(.23)
                XT.XTestFakeKeyEvent(d, ctrl, 0, 0)
                X.XFlush(d)

            def copy_bytes(expected, path, marker, focused=False):
                match = next(r for r in rows(path) if marker in r["text"].lower()
                             and (10 if focused else 280) < int(r["left"]) < (1300 if focused else 925)
                             and (110 if focused else 170) < int(r["top"]) < 700)
                ui.click(int(match["left"]) + int(match["width"]) // 2,
                         int(match["top"]) + int(match["height"]) // 2)
                with child([sys.executable, "-c",
                    "import tkinter as t; r=t.Tk(); r.withdraw(); r.clipboard_clear(); r.clipboard_append('sentinel'); r.update(); r.mainloop()"], env=env):
                    time.sleep(.4)
                    control("a")
                    control("c")
                    time.sleep(.4)
                    actual = sp.check_output([sys.executable, "-c",
                        "import tkinter as t,sys; r=t.Tk(); r.withdraw(); sys.stdout.buffer.write(r.clipboard_get().encode()); r.destroy()"], env=env)
                if expected is not None:
                    assert actual == expected, (actual, expected)
                ui.key("Right")
                return actual

            initial = shot("initial")
            open_file(initial, "beacon.rs")
            code = shot("code-before")
            code_base = measure(code, "beaconmarker")
            wheel(False)
            code_plain = shot("code-wheel")
            assert measure(code_plain, "beaconmarker") == code_base
            wheel(True)
            code_zoom = shot("code-zoom")
            assert measure(code_zoom, "beaconmarker") > code_base
            assert shell(code_zoom) == shell(code), "Code zoom changed the shell"
            copy_bytes(original[rust], code_zoom, "beaconmarker")
            # The Novel navigator exposes Files as a tab after Markdown opens.
            open_file(code_zoom, "harbor.md")
            prose_before = shot("prose-before")
            prose_base = measure(prose_before, "harbormarker")
            wheel(False)
            prose_plain = shot("prose-wheel")
            assert measure(prose_plain, "harbormarker") == prose_base
            wheel(True)
            prose_zoom = shot("prose-zoom")
            assert measure(prose_zoom, "harbormarker") > prose_base
            assert shell(prose_zoom) == shell(prose_before), "Prose zoom changed the shell"
            # The prose adapter copies the rendered selection without Markdown markers.
            copy_bytes(original[prose].replace(b"# ", b"", 1), prose_zoom, "harbormarker")
            # Switch through the file list and check code retained its own zoom.
            open_file(prose_zoom, "Files")
            files = shot("prose-files")
            open_file(files, "beacon.rs")
            code_return = shot("code-return")
            assert measure(code_return, "beaconmarker") == measure(code_zoom, "beaconmarker")
            open_file(code_return, "harbor.md")
            prose_return = shot("prose-return")
            assert measure(prose_return, "harbormarker") == measure(prose_zoom, "harbormarker")
            # F10 opens Focus for the current document and its selected passage.
            marker = next(r for r in rows(prose_return) if "harbormarker" in r["text"].lower()
                          and 280 < int(r["left"]) < 925 and 170 < int(r["top"]) < 700)
            point = (int(marker["left"]) + int(marker["width"]) // 2,
                     int(marker["top"]) + int(marker["height"]) // 2)
            ui.click(*point)
            time.sleep(.4)
            ui.key("Home")
            time.sleep(.3)
            ui.key("End", "Shift_L")
            time.sleep(.5)
            ui.key("F10")
            focused = shot("focused-passage")
            focus_text = sp.check_output(["tesseract", focused, "stdout", "--psm", "11"],
                                         text=True, stderr=sp.DEVNULL).lower()
            assert "selected passage" in focus_text, focus_text
            focus_base = measure(focused, "harbormarker", True)
            marker = next(r for r in rows(focused) if "harbormarker" in r["text"].lower()
                          and 10 < int(r["left"]) < 1300 and 110 < int(r["top"]) < 700)
            wheel(True, (int(marker["left"]) + int(marker["width"]) // 2,
                         int(marker["top"]) + int(marker["height"]) // 2))
            focused_zoom = shot("focused-passage-zoom")
            assert measure(focused_zoom, "harbormarker", True) > focus_base
            assert shell(focused_zoom) == shell(focused), "Focused zoom changed shell"
            selection = copy_bytes(None, focused_zoom, "harbormarker", True)
            assert b"Harbormarker crosses the quiet bay." in selection and b"# Harbor" not in selection, selection
            ui.key("Escape")  # Focus detail uses Back on Escape.
            back = shot("focused-back")
            assert "harbormarker" in " ".join(r["text"].lower() for r in rows(back))
            copy_bytes(original[prose].replace(b"# ", b"", 1), back, "harbormarker")
            assert all(p.read_bytes() == data for p, data in original.items())
            (output / "measurements.json").write_text(json.dumps({
                "binary": fingerprint(binary), "display": "private Xvfb",
                "code": [code_base, measure(code_zoom, "beaconmarker")],
                "prose": [prose_base, measure(prose_zoom, "harbormarker")],
                "focus": [focus_base, measure(focused_zoom, "harbormarker", True)],
                "disk": "unchanged", "selection": "focused passage and full document copied after zoom and Back"
            }, indent=2) + "\n")
    print("PASS document zoom")


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("binary", type=Path)
    p.add_argument("cli", type=Path)
    p.add_argument("output", type=Path)
    args = p.parse_args()
    check(args.binary.resolve(strict=True), args.cli.resolve(strict=True), args.output.resolve())
