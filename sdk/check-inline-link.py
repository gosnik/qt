"""Check inline-link insertion, cancellation, editing and removal in Compose."""
import ctypes as C
import argparse, csv, io, os, subprocess, sys, time
from pathlib import Path
import runpy
from qt_xvfb import X, XT

editor = runpy.run_path(str(Path(__file__).with_name("measure-editor.py")))

def run(binary, output, named=False):
    output.mkdir(parents=True, exist_ok=True)
    with editor["desktop"](Path(binary).resolve(), 60) as (ui, display, _, root):
        path = root / "project-first" / "article.md"
        raw = "Wind at sea.\r\n"
        path.write_bytes(raw.encode())
        editor["palette"](ui, "article")
        editor["palette"](ui, "compose")

        def key(k, *mods):
            for mod in mods:
                code = X.XKeysymToKeycode(ui.d, X.XStringToKeysym(mod.encode()))
                XT.XTestFakeKeyEvent(ui.d, code, 1, 0)
            X.XFlush(ui.d); time.sleep(.12); ui.key(k)
            if mods: time.sleep(.23)
            for mod in reversed(mods):
                code = X.XKeysymToKeycode(ui.d, X.XStringToKeysym(mod.encode()))
                XT.XTestFakeKeyEvent(ui.d, code, 0, 0)
            X.XFlush(ui.d); time.sleep(.25)

        def shot(name):
            time.sleep(.4)
            subprocess.run(["import", "-display", display, "-window", hex(ui.win), output / f"{name}.png"], check=True)

        def button(label):
            shot("toolbar")
            data = subprocess.check_output(["tesseract", output / "toolbar.png", "stdout", "--psm", "11", "tsv"], text=True, stderr=subprocess.DEVNULL)
            rows = list(csv.DictReader(io.StringIO(data), delimiter="\t"))
            for row in rows:
                if "".join(c for c in row["text"].lower() if c.isalnum()) == label.lower():
                    return int(row["left"]) + int(row["width"]) // 2, int(row["top"]) + int(row["height"]) // 2
            raise AssertionError(f"Missing toolbar button {label}")

        def expect(value):
            deadline = time.monotonic() + 8
            while time.monotonic() < deadline:
                if path.read_bytes() == value.encode(): return
                time.sleep(.1)
            raise AssertionError((value.encode(), path.read_bytes()))

        def type_destination(value):
            for char in value:
                if char == "_":
                    key("minus", "Shift_L")
                elif char == "(":
                    key("9", "Shift_L")
                elif char == ")":
                    key("0", "Shift_L")
                elif char == ":":
                    key("semicolon", "Shift_L")
                elif char == "/":
                    key("slash")
                elif char == " ":
                    key("space")
                elif char == ".":
                    key("period")
                elif char.isupper():
                    key(char.lower(), "Shift_L")
                else:
                    key(char)

        def copy_selected():
            key("c", "Control_L")
            return subprocess.check_output([sys.executable, "-c",
                "import tkinter as t; r=t.Tk(); r.withdraw(); print(r.clipboard_get())"],
                env=dict(os.environ, DISPLAY=display), timeout=5).decode().strip()

        X.XResizeWindow.argtypes = [C.c_void_p, C.c_ulong, C.c_uint, C.c_uint]
        X.XResizeWindow(ui.d, ui.win, 940, 880)
        X.XFlush(ui.d)
        time.sleep(1)
        ui.click(350, 240); key("Home", "Control_L")
        for _ in range(4): key("Right", "Shift_L")
        if named:
            first, second = "sea notes (draft).md", "https://example.org/Sea_(novel)"
            original_link = "[Wind](<sea notes (draft).md>) at sea.\r\n"
            edited_link = "[Wind](<https://example.org/Sea_(novel)>) at sea.\r\n"
        else:
            first, second = "notes.md", "sea.md"
            original_link = "[Wind](notes.md) at sea.\r\n"
            edited_link = "[Wind](sea.md) at sea.\r\n"
        prefix = "named-" if named else ""
        ui.click(*button("Link")); shot(prefix + "link-popup")
        type_destination(first); key("Return")
        expect(original_link)
        assert copy_selected() == "Wind"
        key("s", "Control_L"); key("z", "Control_L"); expect(raw)
        key("y", "Control_L"); expect(original_link)
        key("Home", "Control_L")
        for _ in range(4): key("Right", "Shift_L")
        key("l", "Control_L", "Alt_L"); shot(prefix + "link-edit")
        key("a", "Control_L")
        assert copy_selected() == first
        type_destination(second); key("Return")
        expect(edited_link)
        # Cancel after actually modifying the reopened destination.
        key("l", "Control_L", "Alt_L"); key("a", "Control_L")
        assert copy_selected() == second
        key("x"); key("Escape"); expect(edited_link)
        key("z", "Control_L"); expect(original_link)
        key("l", "Control_L", "Alt_L"); shot(prefix + "link-remove")
        ui.click(*button("Remove")); expect(raw)
        key("z", "Control_L"); expect(original_link)
        key("y", "Control_L"); expect(raw)
        assert not (path.parent / "novel.json").exists()
        print("PASS inline link add, copy, reopen, edit, cancel, undo/redo, remove and exact Markdown bytes")

if __name__ == "__main__":
    p = argparse.ArgumentParser(); p.add_argument("binary"); p.add_argument("output", type=Path)
    p.add_argument("--named-drafts", action="store_true")
    a = p.parse_args(); run(a.binary, a.output, a.named_drafts)
