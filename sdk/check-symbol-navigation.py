#!/usr/bin/env python3
"""Isolated Software navigator gate for live, virtualized source symbols."""
import argparse
from pathlib import Path
import runpy
import subprocess as sp
import time

from qt_novelist import copy
from qt_xvfb import X, XT

p = argparse.ArgumentParser(description=__doc__)
p.add_argument("binary", type=Path)
p.add_argument("output", type=Path)
args = p.parse_args()
args.output.mkdir(parents=True, exist_ok=True)
editor = runpy.run_path(str(Path(__file__).with_name("measure-editor.py")))
raw = "// Été 🌊\n" + "".join(f"fn symbol_{i:03}() {{}}\n" for i in range(160))


with editor["desktop"](args.binary.resolve(), 60, large_source=raw.encode()) as (ui, display, server, root):
    path = root / "project-first/Beacon.rs"

    def shot(name):
        time.sleep(.7)
        sp.run(["import", "-display", display, "-window", hex(ui.win),
                args.output / (name + ".png")], check=True)

    def click(x, y):
        ui.click(x, y)
        time.sleep(.4)

    def key(k, mod=None):
        ui.key(k, mod)
        time.sleep(.15)

    editor["palette"](ui, "beacon")
    shot("opened")
    click(105, 136)  # Software navigator Symbols.
    shot("symbols")
    # Navigate to the end of the source, and rename the final symbol in the buffer.
    click(500, 250)
    key("End", "Control_L")
    key("Up")
    key("Home")
    for _ in range(3):
        key("Right")
    key("Right", "Shift_L")
    key("t")  # One same-length edit, so one Undo restores the buffer.
    shot("edited")
    click(50, 182)  # Move the editor away from the target first.
    shot("first-symbol")
    # Scroll the virtualized navigator to the last row.
    XT.XTestFakeMotionEvent(ui.d, -1, 140, 700, 0)
    X.XFlush(ui.d)
    time.sleep(.3)
    for _ in range(75):
        for down in (1, 0):
            XT.XTestFakeButtonEvent(ui.d, 5, down, 0)
            X.XFlush(ui.d)
            time.sleep(.06)
    shot("bottom")
    click(75, 820)
    shot("selected")
    actual = copy(ui, display)
    assert actual == "fn tymbol_159() {}", repr(actual)
    assert path.read_bytes() == raw.encode(), "Unsaved navigation changed disk"
    key("z", "Control_L")
    key("y", "Control_L")
    key("a", "Control_L")
    assert copy(ui, display) == raw.replace("symbol_159", "tymbol_159")
    shot("redo")
    key("z", "Control_L")
    key("a", "Control_L")
    restored = copy(ui, display)
    shot("undo")
    assert restored == raw, (len(restored), len(raw), repr(restored[-80:]))
    assert path.read_bytes() == raw.encode()
    assert not server.streams
    print("PASS live symbol navigation, redo and undo")
