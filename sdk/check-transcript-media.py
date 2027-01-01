"""Exercise transcript image actions on a private Xvfb display."""
import argparse
import base64
import csv
import ctypes as C
import io
import json
import os
from pathlib import Path
import struct
import subprocess
import tempfile
import time
import zlib

from qt_xvfb import Desktop, X, XT, child, fingerprint, private_display, window


def clipboard_png(display):
    lib = C.CDLL("libX11.so.6")
    ptr, ulong, integer = C.c_void_p, C.c_ulong, C.c_int
    lib.XOpenDisplay.argtypes = [C.c_char_p]
    lib.XOpenDisplay.restype = ptr
    lib.XCreateSimpleWindow.argtypes = [ptr, ulong, integer, integer, C.c_uint, C.c_uint, C.c_uint, ulong, ulong]
    lib.XCreateSimpleWindow.restype = ulong
    lib.XDefaultRootWindow.argtypes = [ptr]
    lib.XDefaultRootWindow.restype = ulong
    lib.XInternAtom.argtypes = [ptr, C.c_char_p, integer]
    lib.XInternAtom.restype = ulong
    lib.XConvertSelection.argtypes = [ptr, ulong, ulong, ulong, ulong, ulong]
    lib.XPending.argtypes = [ptr]
    lib.XNextEvent.argtypes = [ptr, ptr]
    lib.XGetWindowProperty.argtypes = [ptr, ulong, ulong, C.c_long, C.c_long, integer, ulong,
                                       C.POINTER(ulong), C.POINTER(integer), C.POINTER(ulong),
                                       C.POINTER(ulong), C.POINTER(ptr)]
    lib.XFree.argtypes = [ptr]
    lib.XFlush.argtypes = [ptr]
    lib.XCloseDisplay.argtypes = [ptr]
    d = lib.XOpenDisplay(display.encode())
    try:
        w = lib.XCreateSimpleWindow(d, lib.XDefaultRootWindow(d), 0, 0, 1, 1, 0, 0, 0)
        atom = lambda name: lib.XInternAtom(d, name, 0)
        prop = atom(b"QT_TEST_IMAGE")
        lib.XConvertSelection(d, atom(b"CLIPBOARD"), atom(b"image/png"), prop, w, 0)
        lib.XFlush(d)
        event = (C.c_long * 24)()
        deadline = time.monotonic() + 5
        while time.monotonic() < deadline:
            if not lib.XPending(d):
                time.sleep(.02)
                continue
            lib.XNextEvent(d, C.byref(event))
            if C.cast(C.byref(event), C.POINTER(integer))[0] != 31:
                continue
            actual, count, remaining, fmt, data = ulong(), ulong(), ulong(), integer(), ptr()
            lib.XGetWindowProperty(d, w, prop, 0, 1000000, 1, 0, C.byref(actual),
                                   C.byref(fmt), C.byref(count), C.byref(remaining), C.byref(data))
            if not data.value or fmt.value != 8:
                raise AssertionError("Clipboard has no PNG target")
            try:
                return C.string_at(data, count.value)
            finally:
                lib.XFree(data)
        raise AssertionError("Clipboard request timed out")
    finally:
        lib.XCloseDisplay(d)


def png():
    def chunk(tag, data):
        return struct.pack(">I", len(data)) + tag + data + struct.pack(">I", zlib.crc32(tag + data))
    return (b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", 64, 32, 8, 2, 0, 0, 0))
            + chunk(b"IDAT", zlib.compress((b"\0" + b"\x22\x88\xcc" * 64) * 32)) + chunk(b"IEND", b""))


def check(binary, output, long=False, compose=False):
    output.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory() as tmp, private_display(60) as (display, d):
        root = Path(tmp)
        home, project = root / "qt", root / "project-first"
        home.mkdir()
        project.mkdir()
        sessions = home / "sessions"
        sessions.mkdir()
        session = sessions / "image.jsonl"
        rows = [
            {"type": "session", "version": 3, "id": "image-test", "timestamp": "2026-12-29T00:00:00Z", "cwd": str(project)},
            {"type": "message", "id": "m0", "parentId": None, "message": {"role": "user", "content": "Show the image"}},
            {"type": "message", "id": "m1", "parentId": "m0", "message": {"role": "assistant",
             "content": [{"type": "text", "text": "Image fixture"}, {"type": "image", "mimeType": "image/png",
             "data": base64.b64encode(png()).decode()}], "stopReason": "stop"}},
        ]
        if long:
            stamp = "2026-12-29T00:00:00.000Z"
            rows = rows[:1]
            def add(kind, **fields):
                index = len(rows)
                rows.append(dict(type=kind, id=f"m{index}", parentId=f"m{index-1}" if index > 1 else None,
                                 timestamp=stamp, **fields))
            add("message", message={"role": "user", "content": "First visual fork"})
            add("branch_summary", summary="West pier surveyed.", fromId="m1")
            add("custom_message", customType="Harbour", display=False, content="NEVER DISPLAY")
            add("custom_message", customType="Harbour", display=True, content="High tide at dawn.")
            add("compaction", tokensBefore=4600, firstKeptEntryId="m1", summary="The chart is incomplete.")
            for n in range(55):
                add("message", message={"role": "user", "content": f"Keep watch number {n}"})
            add("message", message={"role": "user", "content": "Visual fork at the pier"})
            add("message", message={"role": "assistant", "content": [
                {"type": "text", "text": "Image fixture"},
                {"type": "image", "mimeType": "image/png", "data": base64.b64encode(png()).decode()}
            ], "stopReason": "stop"})
        session.write_text("".join(json.dumps(row) + "\n" for row in rows))
        env = dict(HOME=tmp, PATH=os.environ["PATH"], DISPLAY=display, QT_CODING_AGENT_DIR=str(home),
                   XDG_RUNTIME_DIR=tmp, WGPU_BACKEND="vulkan", WINIT_X11_SCALE_FACTOR="1")
        args = [binary, "--cwd", project, "--no-extensions", "--session", session]

        def capture(ui, label):
            time.sleep(1)
            subprocess.run(["import", "-display", display, "-window", hex(ui.win), output / (label + ".png")], check=True)

        with child(args, env=env, cwd=root) as app:
            ui = Desktop(d, window(display, app))
            X.XResizeWindow(d, ui.win, 1320, 990)
            X.XFlush(d)
            time.sleep(1)
            ui.click(1036, 105)
            if compose:
                ui.click(59, 215)
                ui.click(1263, 22)
                capture(ui, "layout-menu")
                ui.click(1235, 135)
                time.sleep(1)
                def move(x):
                    XT.XTestFakeMotionEvent(d, -1, x, 450, 0)
                    X.XFlush(d)
                    time.sleep(.08)
                move(1013)
                XT.XTestFakeButtonEvent(d, 1, 1, 0)
                X.XFlush(d)
                time.sleep(.22)
                for n in range(1, 9):
                    move(int(1013 + (940 - 1013) * n / 8))
                XT.XTestFakeButtonEvent(d, 1, 0, 0)
                X.XFlush(d)
                move(650)
            capture(ui, "preview")
            if long:
                def locate(label):
                    shot = output / "locator.png"
                    capture(ui, "locator")
                    data = subprocess.check_output(["tesseract", shot, "stdout", "tsv"], stderr=subprocess.DEVNULL, text=True)
                    words = list(csv.DictReader(io.StringIO(data), delimiter="\t"))
                    wanted = label.lower().split()
                    for i in range(len(words) - len(wanted) + 1):
                        part = words[i:i+len(wanted)]
                        if [w["text"].lower().strip(".,") for w in part] == wanted:
                            w = part[0]
                            return int(w["left"]) + int(w["width"]) // 2, int(w["top"]) + int(w["height"]) // 2
                    raise AssertionError(f"Cannot locate {label} in {shot}")
                ui.click(*locate("Copy image"))
                time.sleep(.5)
                assert clipboard_png(display).startswith(b"\x89PNG")
                x, y = locate("Save image")
                ui.click(x + 75, y - 27)
                for ch in "saved.png":
                    ui.key("period" if ch == "." else ch)
                ui.click(*locate("Save image"))
                time.sleep(.6)
                assert (project / "saved.png").read_bytes() == png()
                ui.click(*locate("Attach image"))
                capture(ui, "attached")
                def scroll_top():
                    XT.XTestFakeMotionEvent(d, -1, 1150, 350, 0)
                    for _ in range(60):
                        XT.XTestFakeButtonEvent(d, 4, 1, 0)
                        XT.XTestFakeButtonEvent(d, 4, 0, 0)
                    X.XFlush(d)
                    time.sleep(1)
                scroll_top()
                ui.click(*locate("Older"))
                capture(ui, "older")
                scroll_top()
                capture(ui, "earliest")
                ui.click(*locate("Latest"))
                capture(ui, "latest")
                _, y = locate("Visual fork at the pier")
                ui.click(1285, y + 32)
                capture(ui, "fork")
            else:
                ui.click(980, 455)
                time.sleep(.5)
                assert clipboard_png(display).startswith(b"\x89PNG\r\n\x1a\n")
                def enter_name(name):
                    ui.click(1050, 480)
                    ui.key("a", "Control_L")
                    for ch in name:
                        ui.key({".": "period", "/": "slash", "-": "minus"}.get(ch, ch))
                enter_name("saved.png")
                ui.click(983, 505)
                time.sleep(.5)
                assert (project / "saved.png").read_bytes() == png()
                (project / "saved.png").write_bytes(b"existing file")
                ui.click(983, 505)
                time.sleep(.5)
                assert (project / "saved.png").read_bytes() == b"existing file"
                enter_name("../escape.png")
                ui.click(983, 505)
                time.sleep(.5)
                assert not (root / "escape.png").exists()
                ui.click(1080, 455)
                capture(ui, "attached")
        with child(args, env=env, cwd=root) as app:
            ui = Desktop(d, window(display, app))
            X.XResizeWindow(d, ui.win, 1320, 990)
            X.XFlush(d)
            time.sleep(1)
            ui.click(1036, 105)
            capture(ui, "reopened")
        print(f"Binary {fingerprint(binary)}; screenshots in {output}")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--long", action="store_true")
    parser.add_argument("--compose", action="store_true")
    args = parser.parse_args()
    check(args.binary.resolve(strict=True), args.output.resolve(), args.long, args.compose)
