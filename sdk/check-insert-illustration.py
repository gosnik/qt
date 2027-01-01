#!/usr/bin/env python3
"""Exercise the Compose Picture picker in a disposable project and X server."""
import argparse
import csv
import ctypes as C
import io
from pathlib import Path
import re
import runpy
import struct
import subprocess as sp
import time
import zlib

from qt_xvfb import X, XT

editor = runpy.run_path(str(Path(__file__).with_name("measure-editor.py")))


def png():
    def chunk(tag, data):
        return struct.pack(">I", len(data)) + tag + data + struct.pack(">I", zlib.crc32(tag + data))
    return (b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", 64, 32, 8, 2, 0, 0, 0))
            + chunk(b"IDAT", zlib.compress((b"\0" + b"\x22\x88\xcc" * 64) * 32))
            + chunk(b"IEND", b""))


def run(binary, output, search, narrow, jpeg, quick):
    output.mkdir(parents=True, exist_ok=True)
    with editor["desktop"](binary.resolve(), 60) as (ui, display, server, root):
        project = root / "project-first"
        path = project / "article.md"
        reference = "art/pier.jpg" if jpeg else "art/pier.png"
        source = sp.check_output(["convert", "png:-", "-quality", "95", "jpeg:-"], input=png()) if jpeg else png()
        art = project / reference
        art.parent.mkdir(exist_ok=True)
        art.write_bytes(source)
        if search:
            for i in range(24):
                (art.parent / f"boat-{i}.png").write_bytes(png())
        raw = "Before the illustration.\r\n\r\nAfter the illustration.\r\n"
        path.write_bytes(raw.encode())
        editor["palette"](ui, "article")
        editor["palette"](ui, "compose")

        def key(k, mod=None):
            ui.key(k, mod)
            time.sleep(.23)

        def shortcut():
            codes = [X.XKeysymToKeycode(ui.d, X.XStringToKeysym(k)) for k in (b"Control_L", b"Alt_L")]
            for c in codes:
                XT.XTestFakeKeyEvent(ui.d, c, 1, 0)
            if quick:
                j = X.XKeysymToKeycode(ui.d, X.XStringToKeysym(b"j"))
                XT.XTestFakeKeyEvent(ui.d, j, 1, 0)
                XT.XTestFakeKeyEvent(ui.d, j, 0, 0)
            else:
                X.XFlush(ui.d)
                time.sleep(.2)
                key("j")
            for c in reversed(codes):
                XT.XTestFakeKeyEvent(ui.d, c, 0, 0)
            X.XFlush(ui.d)

        def shot(name):
            time.sleep(.7)
            dest = output / (name + ".png")
            sp.run(["import", "-display", display, "-window", hex(ui.win), dest], check=True)
            return dest

        def locate(name, label):
            data = sp.check_output(["tesseract", shot(name), "stdout", "--psm", "11", "tsv"],
                                   stderr=sp.DEVNULL, text=True)
            rows = [r for r in csv.DictReader(io.StringIO(data), delimiter="\t") if r["text"].strip()]
            normal = lambda s: re.sub("[^a-z0-9]", "", s.lower())
            for i, row in enumerate(rows):
                for j in range(1, 5):
                    part = rows[i:i+j]
                    if normal("".join(r["text"] for r in part)) == normal(label):
                        return (int(row["left"]) + int(row["width"]) // 2,
                                int(row["top"]) + int(row["height"]) // 2)
            raise AssertionError((name, label, [r["text"] for r in rows]))

        def expect(data):
            deadline = time.monotonic() + 6
            while path.read_bytes() != data.encode():
                if time.monotonic() >= deadline:
                    raise AssertionError((data.encode(), path.read_bytes()))
                time.sleep(.1)

        def check_image():
            pixels = ui.pixels(195 if narrow else 375, 170, 550, 560)
            def blue(i):
                b, g, r = pixels[i:i+3]
                return abs(b - 204) < 8 and abs(g - 136) < 8 and abs(r - 34) < 8
            count = sum(blue(i) for i in range(0, len(pixels), 4))
            assert count >= 60 * 28, ("Missing preview pixels", count)

        if narrow:
            X.XResizeWindow.argtypes = [C.c_void_p, C.c_ulong, C.c_uint, C.c_uint]
            X.XResizeWindow(ui.d, ui.win, 940, 880)
            X.XFlush(ui.d)
            time.sleep(1)
        ui.click(350, 240)
        key("Home", "Control_L")
        initial_y = locate("start", "Before")[1]
        ui.click(*locate("toolbar", "Picture"))
        ui.click(*locate("cancel", "Cancel"))
        expect(raw)
        key("Home", "Control_L")
        shortcut()
        time.sleep(.7)
        for c in "Harbour lights":
            key("space" if c == " " else c.lower(), "Shift_L" if c.isupper() else None)
        if search:
            key("Tab")
            for c in "pier":
                key(c)
        ui.click(*locate("picker", reference))
        insert = locate("preview", "Insert picture")
        check_image()
        art.write_bytes(b"changed")
        ui.click(*insert)
        locate("stale", "picture changed")
        expect(raw)
        art.write_bytes(source)
        ui.click(*locate("retry", reference))
        insert = locate("ready", "Insert picture")
        check_image()
        ui.click(*insert)
        expected = raw.replace("After", f"![Harbour lights](<{reference}>)\r\n\r\nAfter")
        inserted_y = locate("inserted", "Before")[1]
        print(f"First line at {initial_y} then {inserted_y}", flush=True)
        assert abs(initial_y - inserted_y) <= 1, "Page moved when caption tools appeared"
        expect(expected)
        key("Return", "Control_L")
        locate("reopened", "Show on page")
        check_image()
        key("Escape")
        shot("closed")
        key("z", "Control_L")
        expect(raw)
        key("y", "Control_L")
        expect(expected)
        assert art.read_bytes() == source
        assert not (project / "novel.json").exists() and not server.streams
        print("PASS Compose Picture, cancel, shortcut, stale asset, preview, CRLF, undo and redo")


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("binary", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--search", action="store_true", help="Filter a longer picture list by keyboard")
    parser.add_argument("--narrow", action="store_true", help="Check a 940 pixel window")
    parser.add_argument("--jpeg", action="store_true", help="Use a local JPEG fixture")
    parser.add_argument("--quick", action="store_true", help="Send Ctrl+Alt+J and releases in one flush")
    args = parser.parse_args()
    run(args.binary, args.output, args.search, args.narrow, args.jpeg, args.quick)
