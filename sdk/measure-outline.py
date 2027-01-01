#!/usr/bin/env python3
"""Measure visible editor and heading refresh latency on a private 60 Hz X display."""
import argparse
import hashlib
import json
import mmap
from pathlib import Path
import runpy
import statistics
import subprocess as sp
import time

from qt_novelist import install
from qt_xvfb import MARKDOWN_BUTTON, X, XT

parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("binary", type=Path)
parser.add_argument("cli", type=Path)
parser.add_argument("output", type=Path)
parser.add_argument("--calibrate", action="store_true")
args = parser.parse_args()
if not args.calibrate:
    # Fail before opening a desktop or writing partial comparison results.
    # The per-run reuse check below still verifies actual incremental parsing.
    with args.binary.open("rb") as binary, mmap.mmap(binary.fileno(), 0, access=mmap.ACCESS_READ) as image:
        if image.find(b"QT_OUTLINE_INCREMENTAL") < 0 or image.find(b"QT_OUTLINE_TIMINGS") < 0:
            parser.error("build qt-app with --features outline-probe for the comparison")
args.output.mkdir(parents=True, exist_ok=True)
editor = runpy.run_path(str(Path(__file__).with_name("measure-editor.py")))
install(editor, args.cli)
lines = [f"Ridge {i:05} · A solitary light moved across the water. Beyond it, the shoreline faded into the mist."
         for i in range(10900)]
for n in (8, 4900, 10896):
    light = "torch" if n == 8 else "beacon"
    lines[n - 1] = f"On the café pier 🌙 a {light} marked point {n}."
draft = ("# The harbour\n" + "\n".join(lines) + "\n").encode()
digest = hashlib.sha256(draft).hexdigest()
assert digest == "eb76d9a3130a62de0ba655030fa0ae31f49a5349429981f00670adcc77081a5c"
editor["desktop"].__wrapped__.__globals__["article"] = lambda _: draft


def until(check):
    start = time.monotonic()
    while not check():
        if time.monotonic() - start > 12:
            raise RuntimeError("Timed out waiting for " + check.__name__)
        time.sleep(.004)
    return time.monotonic()


def run(mode, index):
    name = f"{index}-{mode}"
    with editor["desktop"](args.binary.resolve(), 60, outline_probe=mode == "incremental") as (ui, display, server, root):
        path = root / "project-first/article.md"
        assert path.read_bytes() == draft

        def shot(label):
            sp.run(["import", "-display", display, "-window", hex(ui.win),
                    args.output / f"{name}-{label}.png"], check=True)

        def chord(key):
            ctrl = X.XKeysymToKeycode(ui.d, X.XStringToKeysym(b"Control_L"))
            XT.XTestFakeKeyEvent(ui.d, ctrl, 1, 0)
            X.XFlush(ui.d)
            time.sleep(.18)
            ui.key(key)
            time.sleep(.2)
            XT.XTestFakeKeyEvent(ui.d, ctrl, 0, 0)
            X.XFlush(ui.d)
            time.sleep(.3)

        def click(x, y):
            ui.click(x, y)
            time.sleep(.6)

        editor["palette"](ui, "article", settle=1.8)
        editor["palette"](ui, "compose", settle=1.8)
        click(*MARKDOWN_BUTTON)  # Source, matching the original control
        if mode != "closed":
            editor["palette"](ui, "outline", settle=2)
            click(1050, 114)
        click(405, 234)
        chord("Home")
        for _ in range(2):
            ui.key("Right")
            time.sleep(.22)
        time.sleep(1.2)
        shot("before")
        if args.calibrate:
            ui.key("w")
            time.sleep(1.5)
            shot("inserted")
            return
        # Crop glyph interiors away from the caret, dirty state and dock buttons.
        def text():
            return ui.pixels(331, 187, 73, 12)

        def heading():
            return ui.pixels(1040, 203, 63, 10)

        def crops():
            return text(), heading() if mode != "closed" else None

        original = crops()
        ui.key("w")
        time.sleep(1.1)
        inserted = crops()
        shot("inserted")
        assert original[0] != inserted[0] and (mode == "closed" or original[1] != inserted[1])
        ui.key("BackSpace")
        until(lambda: crops() == original)
        time.sleep(.35)
        targets = {"w": inserted, "BackSpace": original}
        samples = []
        for i in range(7):
            for key in ("w", "BackSpace"):
                start = ui.key(key)
                visible = until(lambda: text() == targets[key][0])
                listed = None
                if mode != "closed":
                    listed = until(lambda: heading() == targets[key][1])
                samples.append(dict(pair=i, key=key, edit_ms=(visible-start)*1000,
                                    outline_ms=None if listed is None else (listed-start)*1000))
                time.sleep(.35)
        assert path.read_bytes() == draft
        for key in "abcde":
            ui.key(key)
            time.sleep(.06)
        time.sleep(.8)
        chord("s")
        until(lambda: path.read_bytes() == b"# abcde" + draft[2:])
        for _ in range(5):
            ui.key("BackSpace")
            time.sleep(.06)
        time.sleep(.8)
        chord("s")
        until(lambda: path.read_bytes() == draft)
        assert not server.streams
        probe = [line for line in (root / "qt.log").read_text().splitlines() if line.startswith("outline ")]
        if mode == "incremental":
            assert sum("reused=true" in line for line in probe) >= 14, probe
        return dict(mode=mode, samples=samples, probe=probe)


if args.calibrate:
    run("commonmark", 0)
else:
    report = {"draft": digest, "binary": hashlib.sha256(args.binary.read_bytes()).hexdigest(), "runs": []}
    for index, mode in enumerate(("closed", "commonmark", "incremental", "incremental", "commonmark", "closed")):
        result = run(mode, index)
        report["runs"].append(result)
        (args.output / "results.json").write_text(json.dumps(report, indent=2))
        print(mode, statistics.median(s["edit_ms"] for s in result["samples"] if s["pair"]), flush=True)
