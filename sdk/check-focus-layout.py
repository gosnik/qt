#!/usr/bin/env python3
"""Verify Focus layout entry and Escape restore the prior selection on private Xvfb."""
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


def check(binary, output):
    output.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="qt-focus-layout-") as tmp, private_display(60) as (display, d):
        root = Path(tmp)
        home, project = root / "agent", root / "project-first"
        home.mkdir()
        project.mkdir()
        source = project / "beacon.rs"
        original = b"pub fn beaconmarker() { }\npub fn other() { }\n"
        source.write_bytes(original)
        env = dict(HOME=tmp, PATH=os.environ["PATH"], QT_CODING_AGENT_DIR=str(home),
                   DISPLAY=display, XDG_RUNTIME_DIR=tmp, WGPU_BACKEND="vulkan")
        with (output / "app.log").open("w") as log, child(
            [binary, "--cwd", project, "--no-extensions"], cwd=project, env=env, stderr=log
        ) as app:
            win = window(display, app)
            ui = Desktop(d, win)
            time.sleep(2)

            def shot(label):
                time.sleep(.8)
                path = output / (label + ".png")
                sp.run(["import", "-display", display, "-window", hex(win), path], check=True)
                return path

            def rows(path):
                data = sp.check_output(["tesseract", path, "stdout", "--psm", "11", "tsv"],
                                       text=True, stderr=sp.DEVNULL)
                return [r for r in csv.DictReader(io.StringIO(data), delimiter="\t") if r["text"].strip()]

            def click_word(path, text, xmin, xmax, ymin, ymax):
                matches = [r for r in rows(path) if "".join(c for c in r["text"].lower() if c.isalnum()) == "".join(c for c in text.lower() if c.isalnum())
                           and xmin <= int(r["left"]) < xmax and ymin <= int(r["top"]) < ymax]
                assert matches, (path, text)
                r = matches[0]
                ui.click(int(r["left"]) + int(r["width"]) // 2,
                         int(r["top"]) + int(r["height"]) // 2)

            def control(key):
                ctrl = X.XKeysymToKeycode(d, X.XStringToKeysym(b"Control_L"))
                XT.XTestFakeKeyEvent(d, ctrl, 1, 0)
                X.XFlush(d)
                time.sleep(.12)
                ui.key(key)
                time.sleep(.23)
                XT.XTestFakeKeyEvent(d, ctrl, 0, 0)
                X.XFlush(d)

            def selected():
                with child([sys.executable, "-c",
                    "import tkinter as t; r=t.Tk(); r.withdraw(); r.clipboard_clear(); r.clipboard_append('sentinel'); r.update(); r.mainloop()"], env=env):
                    time.sleep(.4)
                    control("c")
                    time.sleep(.4)
                    return sp.check_output([sys.executable, "-c",
                        "import tkinter as t,sys; r=t.Tk(); r.withdraw(); sys.stdout.buffer.write(r.clipboard_get().encode()); r.destroy()"], env=env)

            initial = shot("initial")
            click_word(initial, "beacon.rs", 0, 270, 0, 850)
            opened = shot("opened")
            click_word(opened, "beaconmarker", 270, 925, 170, 700)
            time.sleep(.4)
            ui.key("Home")
            time.sleep(.3)
            ui.key("End", "Shift_L")
            time.sleep(.4)
            before = selected()
            assert before == b"pub fn beaconmarker() { }", before
            prior = shot("prior-layout")
            ui.key("k", "Control_L")
            time.sleep(.6)
            ui.key("a", "Control_L")
            time.sleep(.3)
            for key in "focus":
                ui.key(key)
                time.sleep(.05)
            palette = shot("focus-palette")
            # The layout entry is distinct from the Focus editor command.
            candidates = [r for r in rows(palette) if r["text"].lower().strip(".,:") == "focus"
                          and 400 <= int(r["left"]) < 920 and 140 <= int(r["top"]) < 600]
            assert candidates, "Focus layout missing from palette"
            r = candidates[0]
            ui.click(int(r["left"]) + int(r["width"]) // 2, int(r["top"]) + int(r["height"]) // 2)
            focused = shot("focus-layout")
            focused_words = {"".join(c for c in r["text"].lower() if c.isalnum()) for r in rows(focused)}
            assert "beaconmarker" in focused_words, focused_words
            # Focus layout should hide the original navigator and companion docks.
            assert "navigator" not in focused_words and "companion" not in focused_words, focused_words
            # Open the actual layout menu. Its first Escape belongs to the menu,
            # and must leave Focus and the editor selection intact.
            click_word(focused, "Focus", 1050, 1320, 0, 100)
            menu = shot("focus-layout-menu")
            menu_words = {"".join(c for c in r["text"].lower() if c.isalnum()) for r in rows(menu)}
            assert {"reset", "layout"} <= menu_words, menu_words
            ui.key("Escape")
            dismissed = shot("focus-menu-dismissed")
            dismissed_words = {"".join(c for c in r["text"].lower() if c.isalnum()) for r in rows(dismissed)}
            assert "beaconmarker" in dismissed_words and "navigator" not in dismissed_words and "companion" not in dismissed_words, dismissed_words
            assert not {"reset", "layout"} <= dismissed_words, dismissed_words
            ui.key("Escape")
            restored = shot("restored-layout")
            restored_words = {"".join(c for c in r["text"].lower() if c.isalnum()) for r in rows(restored)}
            assert {"navigator", "companion", "beaconmarker"} <= restored_words, restored_words
            after = selected()
            assert after == before, (before, after)
            assert source.read_bytes() == original
            (output / "observations.json").write_text(json.dumps({
                "binary": fingerprint(binary), "display": "private Xvfb",
                "selection": before.decode(), "restored_selection": after.decode(),
                "disk": "unchanged", "popup_escape": "menu dismissed; Focus retained", "layout": "Navigator and Companion restored"
            }, indent=2) + "\n")
    print("PASS Focus layout and Escape restore")


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("binary", type=Path)
    p.add_argument("output", type=Path)
    args = p.parse_args()
    check(args.binary.resolve(strict=True), args.output.resolve())
