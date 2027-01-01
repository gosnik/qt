#!/usr/bin/env python3
"""Exercise native Companion detach, redock and preset switching on private Xvfb."""
import argparse
import csv
import ctypes as C
import io
import json
import os
from pathlib import Path
import re
import runpy
import subprocess as sp
import tempfile
import time

from qt_novelist import copy
from qt_xvfb import Desktop, X, XT, child, fingerprint, private_display, window


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("output", type=Path)
    args = parser.parse_args()
    binary, out = args.binary.resolve(strict=True), args.output.resolve()
    out.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="qt-native-companion-") as tmp, private_display(60) as (display, d):
        root = Path(tmp)
        home, project = root / "agent", root / "project-first"
        home.mkdir()
        project.mkdir()
        (home / "projects.json").write_text(json.dumps({"projects": [{"path": str(project)}]}))
        source = b"# Harbor\n\nQuiet crossing.\n"
        (project / "Harbor.md").write_bytes(source)
        env = dict(HOME=tmp, PATH=os.environ["PATH"], DISPLAY=display,
                   QT_CODING_AGENT_DIR=str(home), XDG_RUNTIME_DIR=tmp,
                   WGPU_BACKEND="vulkan", PI_OFFLINE="1")
        with child([binary, "--cwd", project, "--no-extensions"], cwd=project, env=env) as app:
            primary = window(display, app)
            ui = Desktop(d, primary)
            time.sleep(2)
            X.XDefaultRootWindow.argtypes = [C.c_void_p]
            X.XDefaultRootWindow.restype = C.c_ulong
            X.XTranslateCoordinates.argtypes = [C.c_void_p, C.c_ulong, C.c_ulong, C.c_int, C.c_int,
                                                 C.POINTER(C.c_int), C.POINTER(C.c_int), C.POINTER(C.c_ulong)]
            X.XMoveWindow.argtypes = [C.c_void_p, C.c_ulong, C.c_int, C.c_int]
            def tree():
                return sp.check_output(["xwininfo", "-display", display, "-root", "-tree"], text=True)
            def find(title, present=True):
                for _ in range(100):
                    listing = tree()
                    match = re.search(r'(0x[0-9a-f]+) "' + re.escape(title) + r'"', listing)
                    if bool(match) == present:
                        return int(match[1], 16) if match else None
                    if app.poll() is not None:
                        raise RuntimeError(f"App exited: {app.returncode}")
                    time.sleep(.15)
                raise AssertionError(f"Window {title!r} present={present}: {listing}")
            def shot(win, name):
                time.sleep(.8)
                path = out / (name + ".png")
                sp.run(["import", "-display", display, "-window", hex(win), path], check=True)
                return path
            def point(path, phrase):
                tsv = sp.check_output(["tesseract", path, "stdout", "--psm", "11", "tsv"],
                                      text=True, stderr=sp.DEVNULL)
                words = [r for r in csv.DictReader(io.StringIO(tsv), delimiter="\t") if r["text"].strip()]
                norm = lambda s: "".join(c for c in s.lower() if c.isalnum())
                target = [norm(word) for word in phrase.split()]
                for i in range(len(words) - len(target) + 1):
                    part = words[i:i + len(target)]
                    if [norm(r["text"]) for r in part] == target:
                        left = min(int(r["left"]) for r in part)
                        top = min(int(r["top"]) for r in part)
                        right = max(int(r["left"]) + int(r["width"]) for r in part)
                        bottom = max(int(r["top"]) + int(r["height"]) for r in part)
                        return (left + right) // 2, (top + bottom) // 2
                raise AssertionError(f"Missing {phrase!r} in {path}")
            def click(win, x, y, button=1):
                xx, yy, child_win = C.c_int(), C.c_int(), C.c_ulong()
                X.XTranslateCoordinates(d, win, X.XDefaultRootWindow(d), x, y,
                                        C.byref(xx), C.byref(yy), C.byref(child_win))
                XT.XTestFakeMotionEvent(d, -1, xx.value, yy.value, 0)
                X.XFlush(d)
                time.sleep(.15)
                for down in (1, 0):
                    XT.XTestFakeButtonEvent(d, button, down, 0)
                    X.XFlush(d)
                    time.sleep(.08)
                time.sleep(.6)
            def click_text(win, name, phrase):
                click(win, *point(shot(win, name), phrase))
            def detach(prefix):
                x, y = point(shot(primary, prefix + "-tabs"), "Companion")
                click(primary, x, y, 3)
                click_text(primary, prefix + "-menu", "Open in separate window")
                win = find("qt — Companion · project-first")
                X.XMoveWindow(d, win, 850, 70)
                X.XSetInputFocus(d, win, 2, 0)
                X.XFlush(d)
                return win

            # Open and change the Markdown buffer without saving.
            click_text(primary, "01-initial", "Harbor.md")
            shot(primary, "01b-opened")
            click(primary, 363, 815)  # View menu
            shot(primary, "01c-view")
            click(primary, 389, 785)  # Disable autosave
            ui.key("Escape")
            click(primary, 520, 230)
            ui.key("Home", "Control_L")
            ui.key("x")
            time.sleep(.6)
            ui.key("a", "Control_L")
            actual = copy(ui, display)
            assert actual == "xHarbor\n\nQuiet crossing.\n", repr(actual)
            # Keep the full editor selection while the native pane opens.
            shot(primary, "02-dirty-editor")
            companion = detach("03-companion")
            context = shot(companion, "04-detached")
            point(context, "Unsaved changes")
            point(context, "Selection")
            click_text(companion, "05-chat-tab", "Chat")
            click(companion, 100, 610)  # Native composer, verified by 05-chat-tab
            for key in "unsent":
                ui.key(key)
                time.sleep(.08)
            time.sleep(.6)
            ui.key("a", "Control_L")
            actual = copy(ui, display)
            assert actual == "unsent", repr(actual)
            ui.key("End")
            shot(companion, "07-unsent")
            click(companion, 125, 20)  # Dock back
            find("qt — Companion · project-first", False)
            click(primary, 1100, 300)
            shot(primary, "09-docked")
            # The draft is still present in the same chat and no request was sent.
            click_text(primary, "10-chat", "unsent")
            ui.key("a", "Control_L")
            assert copy(ui, display) == "unsent"
            X.XSetInputFocus(d, primary, 2, 0)
            click(primary, 520, 230)
            ui.key("a", "Control_L")
            assert copy(ui, display) == "xHarbor\n\nQuiet crossing.\n"
            shot(primary, "11-editor-retained")
            companion = detach("12-again")
            # A native close request on the dirty primary opens its confirmation.
            close_window = runpy.run_path(str(Path(__file__).with_name("check-native-panel.py")))["close_window"]
            X.XSetInputFocus(d, primary, 2, 0)
            close_window(d, primary)
            modal = shot(primary, "12b-close-confirmation")
            modal_text = sp.check_output(
                ["convert", modal, "-crop", "400x160+460+365", "+repage", "-resize", "300%", "png:-"]
            )
            modal_text = sp.check_output(
                ["tesseract", "stdin", "stdout", "--psm", "6"], input=modal_text, stderr=sp.DEVNULL
            ).decode()
            assert "Cancel" in modal_text and "Unsaved" in modal_text, modal_text
            blocked = shot(companion, "12c-blocked")
            crop = sp.check_output(
                ["convert", blocked, "-crop", "750x80+0+0", "+repage", "-resize", "250%", "png:-"]
            )
            message = sp.check_output(
                ["tesseract", "stdin", "stdout", "--psm", "6"], input=crop, stderr=sp.DEVNULL
            ).decode()
            assert "Finish the current action in the main window to continue." in message, message
            click(companion, 100, 610)
            for key in "blocked":
                ui.key(key)
                time.sleep(.08)
            shot(companion, "12d-blocked-typing")
            X.XSetInputFocus(d, primary, 2, 0)
            click(primary, 528, 467)  # Cancel in the verified primary modal
            X.XSetInputFocus(d, companion, 2, 0)
            click(companion, 100, 610)
            ui.key("a", "Control_L")
            assert copy(ui, display) == "unsent", "Modal allowed changes to native draft"
            shot(companion, "12f-draft-after-cancel")
            X.XSetInputFocus(d, primary, 2, 0)
            ui.key("k", "Control_L")
            time.sleep(.6)
            for key in "compose":
                ui.key(key)
                time.sleep(.05)
            shot(primary, "13-preset-picker")
            ui.key("Return")
            find("qt — Companion · project-first", False)
            shot(primary, "14-preset-switched")
            assert (project / "Harbor.md").read_bytes() == source
            assert app.poll() is None
    print("PASS native Companion, retained drafts and preset cleanup", fingerprint(binary))


if __name__ == "__main__":
    main()
