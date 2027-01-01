#!/usr/bin/env python3
"""Check AltGr, clipboard shortcuts and a live switch to US International on private X11."""
import argparse
from contextlib import ExitStack
import os
from pathlib import Path
import runpy
import subprocess
import sys
import time

from qt_xvfb import X, XT, child

editor = runpy.run_path(str(Path(__file__).with_name("measure-editor.py")))


def run(binary, output):
    output.mkdir(parents=True, exist_ok=True)
    with editor["desktop"](binary.resolve(), 60) as (ui, display, server, root), ExitStack() as stack:
        path = root / "project-first" / "article.md"
        path.write_bytes(b"Tide.\r\n")
        editor["palette"](ui, "article")
        editor["palette"](ui, "compose")
        subprocess.run(["setxkbmap", "-display", display, "-layout", "pl"], check=True)
        time.sleep(.6)
        ui.click(350, 240)
        ui.key("Home", "Control_L")
        time.sleep(.5)

        def send(name, down):
            code = X.XKeysymToKeycode(ui.d, X.XStringToKeysym(name.encode()))
            assert code, name
            XT.XTestFakeKeyEvent(ui.d, code, down, 0)

        env = {**os.environ, "DISPLAY": display}
        stack.enter_context(child(
            [sys.executable, "-c",
             "import tkinter as t; r=t.Tk(); r.withdraw(); r.clipboard_clear(); "
             "r.clipboard_append('SENTINEL'); r.update(); r.mainloop()"],
            env=env,
        ))
        time.sleep(.4)

        def clipboard():
            return subprocess.check_output(
                [sys.executable, "-c",
                 "import tkinter as t; r=t.Tk(); r.withdraw(); print(r.clipboard_get())"],
                env=env,
                timeout=3,
            ).decode().strip()

        expected = ""
        for ctrl in (False, True):
            if ctrl:
                send("Control_L", 1)
            send("ISO_Level3_Shift", 1)
            X.XFlush(ui.d)
            time.sleep(.2)
            for key in "fjlcxv":
                ui.key(key)
                time.sleep(.25)
            send("ISO_Level3_Shift", 0)
            if ctrl:
                send("Control_L", 0)
            X.XFlush(ui.d)
            time.sleep(.35)
            ui.key("s", "Control_L")
            time.sleep(.8)
            name = "control-altgr" if ctrl else "altgr"
            subprocess.run(["import", "-display", display, "-window", hex(ui.win),
                            output / (name + ".png")], check=True)
            expected += "æəłćź„"
            assert path.read_bytes() == (expected + "Tide.\r\n").encode(), (name, path.read_bytes())
            assert clipboard() == "SENTINEL", (name, clipboard())
            print("PASS", name, expected)
        before_clipboard = path.read_bytes()
        ui.key("Home", "Control_L")
        ui.key("End", "Shift_L")
        ui.key("c", "Control_L")
        time.sleep(.3)
        copied = clipboard()
        assert copied == before_clipboard.decode().strip(), copied

        def edit_and_save(key):
            send("Control_L", 1)
            for letter in (key, "s"):
                send(letter, 1)
                send(letter, 0)
            send("Control_L", 0)
            X.XFlush(ui.d)

        edit_and_save("x")
        time.sleep(.8)
        subprocess.run(["import", "-display", display, "-window", hex(ui.win),
                        output / "cut.png"], check=True)
        assert path.read_bytes() == b"\r\n", path.read_bytes()
        edit_and_save("v")
        time.sleep(.8)
        assert path.read_bytes() == before_clipboard
        assert not server.streams and not (path.parent / "novel.json").exists()
        print("PASS ordinary copy, cut, paste and exact CRLF")

        subprocess.run(["setxkbmap", "-display", display, "-layout", "us",
                        "-variant", "intl"], check=True)
        time.sleep(.5)
        ui.key("Home", "Control_L")
        time.sleep(.3)
        for key in ("e", "space"):
            ui.key("dead_acute")
            time.sleep(.15)
            ui.key(key)
            time.sleep(.35)
        ui.key("x")
        ui.key("s", "Control_L")
        time.sleep(.8)
        assert path.read_bytes() == "é'x".encode() + before_clipboard, path.read_bytes()
        assert clipboard() == copied
        assert not server.streams and not (path.parent / "novel.json").exists()
        print("PASS layout switch, composed accent, literal apostrophe and immediate Save")


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("binary", type=Path)
    parser.add_argument("output", type=Path)
    args = parser.parse_args()
    run(args.binary, args.output)
