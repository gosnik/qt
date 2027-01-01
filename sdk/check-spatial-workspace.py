#!/usr/bin/env python3
"""Exercise Portfolio placement and bookmarks on a private display."""
import argparse
import importlib.util
import json
import os
from pathlib import Path
import subprocess
import tempfile
import time

from qt_xvfb import Desktop, X, XT, child, fingerprint, private_display, window

spec = importlib.util.spec_from_file_location("portfolio_fixture", Path(__file__).with_name("measure-portfolio.py"))
fixture_module = importlib.util.module_from_spec(spec)
spec.loader.exec_module(fixture_module)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("output", type=Path)
    args = parser.parse_args()
    binary, out = args.binary.resolve(strict=True), args.output.resolve()
    out.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="qt-spatial-") as tmp, private_display(60) as (display, d):
        root = Path(tmp)
        home, atlas = fixture_module.fixture(root, 5)
        env = dict(HOME=tmp, PATH=os.environ["PATH"], DISPLAY=display, QT_CODING_AGENT_DIR=str(home),
                   XDG_RUNTIME_DIR=tmp, WGPU_BACKEND="vulkan", PI_OFFLINE="1")
        def launch():
            return child([binary, "--cwd", root / "project-first", "--no-extensions"], env=env, cwd=root)
        def state():
            return json.loads(atlas.read_text())["workspace"]
        def shot(ui, name):
            time.sleep(.8)
            path = out / (name + ".png")
            subprocess.run(["import", "-display", display, "-window", hex(ui.win), path], check=True)
            return path
        def ocr(path):
            return subprocess.check_output(["tesseract", path, "stdout"], stderr=subprocess.DEVNULL, text=True).lower()
        def key(ui, k, mod=None):
            ui.key(k, mod)
            time.sleep(.2)
        with launch() as app:
            ui = Desktop(d, window(display, app))
            time.sleep(1)
            key(ui, "F6")
            shot(ui, "initial")
            initial = state()
            project_key = next(k for k, v in initial["positions"].items() if v == {"x": 0.0, "y": 0.0})
            ui.click(450, 249)
            time.sleep(.3)
            key(ui, "Right", "Shift_L")
            time.sleep(1)
            moved = state()
            assert moved["positions"][project_key] != initial["positions"][project_key], (initial, moved)
            assert all(v == moved["positions"][k] for k, v in initial["positions"].items() if k != project_key)
            key(ui, "Left")
            time.sleep(1)
            assert state()["positions"] == moved["positions"]
            shot(ui, "keyboard-move")
            # Force publication failure, then change the pose again while
            # publication is blocked. The latest snapshot must retry while
            # Portfolio is hidden.
            saved = atlas.with_suffix(".backup")
            atlas.rename(saved)
            atlas.mkdir()
            ui.click(460, 249)
            key(ui, "Right", "Shift_L")
            key(ui, "Right", "Shift_L")
            time.sleep(2)
            shot(ui, "save-blocked")
            key(ui, "F7")
            shot(ui, "map-hidden")
            atlas.rmdir()
            saved.rename(atlas)
            deadline = time.monotonic() + 15
            while state()["positions"][project_key] == moved["positions"][project_key]:
                assert time.monotonic() < deadline, "Failed map save did not retry while hidden"
                time.sleep(.2)
            recovered = state()
            assert recovered["positions"][project_key]["x"] > moved["positions"][project_key]["x"]
        with launch() as app:
            ui = Desktop(d, window(display, app))
            time.sleep(1)
            key(ui, "F6")
            shot(ui, "restored")
            assert state()["positions"] == recovered["positions"]
            assert state()["camera"] == recovered["camera"]
            assert state()["lens"] == recovered["lens"]
            ui.click(32, 22)
            time.sleep(.3)
            XT.XTestFakeMotionEvent(d, -1, 60, 54, 0)
            X.XFlush(d)
            time.sleep(.3)
            ui.click(60, 54)
            shot(ui, "bookmark-keyboard")
            ui.click(270, 54)
            key(ui, "a", "Control_L")
            for ch in "map-home":
                key(ui, "minus" if ch == "-" else ch)
            ui.click(245, 78)
            time.sleep(1.5)
            marked = state()
            assert "map-home" in marked["marks"], marked
            ui.click(500, 134)  # Resources
            ui.click(803, 134)  # Zoom in
            time.sleep(1.5)
            away = state()
            assert away["lens"] == "Resources" and away["camera"] != marked["camera"], away
            ui.click(32, 22)
            time.sleep(.3)
            ui.click(60, 54)
            shot(ui, "bookmark-list")
            ui.click(270, 119)
            time.sleep(1.5)
            recalled = state()
            assert recalled["camera"] == marked["camera"] and recalled["lens"] == marked["lens"], (marked, recalled)
            shot(ui, "bookmark-recalled")
            ui.click(430, 384)  # Notes.md
            time.sleep(1)
            shot(ui, "document-open")
            ui.click(32, 22)
            time.sleep(.3)
            ui.click(60, 54)
            time.sleep(.4)
            ui.click(270, 54)
            key(ui, "a", "Control_L")
            for ch in "note-mark":
                key(ui, "minus" if ch == "-" else ch)
            ui.click(245, 78)
            time.sleep(1.5)
            assert "note-mark" in state()["marks"], state()
            key(ui, "F6")
        # The bookmarked file is removed only in the disposable fixture.
        (root / "project-first" / "Notes.md").unlink()
        with launch() as app:
            ui = Desktop(d, window(display, app))
            time.sleep(1)
            key(ui, "F6")
            ui.click(500, 134)  # Change lens before the stale recall.
            ui.click(803, 134)
            time.sleep(1.5)
            ui.click(32, 22)
            time.sleep(.3)
            ui.click(60, 54)
            time.sleep(.4)
            ui.click(270, 119)  # Recall the persisted map bookmark after restart.
            time.sleep(1.5)
            restored_mark = state()
            assert restored_mark["camera"] == marked["camera"] and restored_mark["lens"] == marked["lens"]
            shot(ui, "bookmark-after-restart")
            ui.click(500, 134)
            ui.click(803, 134)
            time.sleep(1.5)
            before = state()
            ui.click(32, 22)
            time.sleep(.3)
            ui.click(60, 54)
            shot(ui, "stale-list")
            # Bookmarks are alphabetically ordered: map-home, note-mark.
            ui.click(270, 146)
            time.sleep(1.5)
            after = state()
            assert after["camera"] == before["camera"] and after["lens"] == before["lens"], (before, after)
            assert not (root / "project-first" / "Notes.md").exists()
            stale = ocr(shot(ui, "stale-recall"))
            assert "cannot reopen" in stale and "notes.md" in stale, stale
            key(ui, "F7")
            ui.click(90, 218)  # Open the existing compile_commands.json.
            time.sleep(1)
            other = shot(ui, "other-editor")
            tab = out / "editor-tab.png"
            subprocess.run(["convert", other, "-crop", "650x35+270+90", "+repage", tab], check=True)
            assert "compile" in ocr(tab), ocr(tab)
            ui.click(32, 22)
            time.sleep(.3)
            ui.click(60, 54)
            time.sleep(.4)
            ui.click(270, 146)
            time.sleep(1.5)
            editor = ocr(shot(ui, "stale-from-editor"))
            assert "cannot reopen" in editor and "compile_commands" in editor, editor
            assert state()["camera"] == before["camera"] and state()["lens"] == before["lens"]
        print(f"Captured {fingerprint(binary)} in {out}")


if __name__ == "__main__":
    main()
