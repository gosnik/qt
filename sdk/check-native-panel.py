#!/usr/bin/env python3
"""Verify detached Navigator/Threads on a private Xvfb display."""
import argparse
import csv
import ctypes as C
import io
import json
import os
from pathlib import Path
import re
import subprocess as sp
import tempfile
import time

from qt_novelist import copy
from qt_xvfb import Desktop, X, XT, child, fingerprint, private_display, window


class ClientMessage(C.Structure):
    _fields_ = [
        ("type", C.c_int), ("serial", C.c_ulong), ("send_event", C.c_int),
        ("display", C.c_void_p), ("window", C.c_ulong), ("message_type", C.c_ulong),
        ("format", C.c_int), ("data", C.c_long * 5),
    ]


class Event(C.Union):
    _fields_ = [("client", ClientMessage), ("pad", C.c_long * 24)]


def close_window(d, win):
    X.XInternAtom.argtypes = [C.c_void_p, C.c_char_p, C.c_int]
    X.XInternAtom.restype = C.c_ulong
    X.XSendEvent.argtypes = [C.c_void_p, C.c_ulong, C.c_int, C.c_long, C.POINTER(Event)]
    event = Event()
    event.client.type = 33
    event.client.display = d
    event.client.window = win
    event.client.message_type = X.XInternAtom(d, b"WM_PROTOCOLS", 0)
    event.client.format = 32
    event.client.data[0] = X.XInternAtom(d, b"WM_DELETE_WINDOW", 0)
    X.XSendEvent(d, win, 0, 0, C.byref(event))
    X.XFlush(d)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--drag-back", action="store_true",
                        help="Verify native drag-back, cancellation and missed targets")
    parser.add_argument("--drag-group", action="store_true",
                        help="Verify dropping a detached Navigator onto another dock group")
    args = parser.parse_args()
    binary = args.binary.resolve(strict=True)
    out = args.output.resolve()
    out.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="qt-native-panel-") as tmp, private_display(
        60, scale=2 if args.drag_back or args.drag_group else 1
    ) as (display, d):
        root = Path(tmp)
        home, project = root / "agent", root / "project-first"
        home.mkdir()
        project.mkdir()
        (home / "projects.json").write_text(json.dumps({"projects": [{"path": str(project)}]}))
        source = b"pub fn harbor() -> u32 { 42 }\n"
        (project / "Harbor.rs").write_bytes(source)
        env = dict(HOME=tmp, PATH=os.environ["PATH"], DISPLAY=display,
                   QT_CODING_AGENT_DIR=str(home), XDG_RUNTIME_DIR=tmp,
                   WGPU_BACKEND="vulkan", PI_OFFLINE="1")
        with child([binary, "--cwd", project, "--no-extensions"], cwd=project, env=env) as app:
            primary = window(display, app)
            ui = Desktop(d, primary)
            time.sleep(2)

            def tree():
                return sp.check_output(["xwininfo", "-display", display, "-root", "-tree"], text=True)

            def find(title, present=True):
                for _ in range(100):
                    listing = tree()
                    match = re.search(r'(0x[0-9a-f]+) "' + re.escape(title) + r'"', listing)
                    if bool(match) == present:
                        return int(match[1], 16) if match else None
                    time.sleep(.15)
                raise AssertionError(f"Window {title!r} present={present}:\n{listing}")

            def shot(win, name):
                time.sleep(.8)
                path = out / (name + ".png")
                sp.run(["import", "-display", display, "-window", hex(win), path], check=True)
                return path

            def point(path, phrase):
                tsv = sp.check_output(["tesseract", path, "stdout", "--psm", "11", "tsv"],
                                      text=True, stderr=sp.DEVNULL)
                words = [r for r in csv.DictReader(io.StringIO(tsv), delimiter="\t") if r["text"].strip()]
                normalize = lambda s: "".join(c for c in s.lower() if c.isalnum())
                target = [normalize(word) for word in phrase.split()]
                if phrase == "Harbor.rs":
                    target = ["harbors"]  # Tesseract drops the dot and one r at this scale.
                for i in range(len(words) - len(target) + 1):
                    part = words[i:i + len(target)]
                    if [normalize(r["text"]) for r in part] == target:
                        x = min(int(r["left"]) for r in part)
                        y = min(int(r["top"]) for r in part)
                        right = max(int(r["left"]) + int(r["width"]) for r in part)
                        bottom = max(int(r["top"]) + int(r["height"]) for r in part)
                        return (x + right) // 2, (y + bottom) // 2
                raise AssertionError(f"Missing {phrase!r} in {path}")

            X.XDefaultRootWindow.argtypes = [C.c_void_p]
            X.XDefaultRootWindow.restype = C.c_ulong
            X.XTranslateCoordinates.argtypes = [C.c_void_p, C.c_ulong, C.c_ulong, C.c_int, C.c_int,
                                               C.POINTER(C.c_int), C.POINTER(C.c_int), C.POINTER(C.c_ulong)]

            def absolute(win, x, y):
                xx, yy, child_win = C.c_int(), C.c_int(), C.c_ulong()
                X.XTranslateCoordinates(d, win, X.XDefaultRootWindow(d), x, y,
                                        C.byref(xx), C.byref(yy), C.byref(child_win))
                return xx.value, yy.value

            def click(win, x, y, button=1):
                x, y = absolute(win, x, y)
                XT.XTestFakeMotionEvent(d, -1, x, y, 0)
                X.XFlush(d)
                time.sleep(.15)
                for down in (1, 0):
                    XT.XTestFakeButtonEvent(d, button, down, 0)
                    X.XFlush(d)
                    time.sleep(.08)
                time.sleep(.6)

            def click_text(win, name, phrase):
                click(win, *point(shot(win, name), phrase))

            def detach(pane, prefix):
                p = shot(primary, prefix + "-tabs")
                x, y = point(p, pane)
                click(primary, x, y, 3)
                menu = shot(primary, prefix + "-menu")
                click(primary, *point(menu, "Open in separate window"))
                return find(f"qt — {pane} · project-first")

            X.XMoveWindow.argtypes = [C.c_void_p, C.c_ulong, C.c_int, C.c_int]
            if args.drag_back or args.drag_group:
                click_text(primary, "drag-open-file", "Harbor.rs")
                X.XSetInputFocus(d, primary, 2, 0)
                click(primary, 500, 250)
                ui.key("Home", "Control_L")
                ui.key("x")
                time.sleep(.6)
                ui.key("a", "Control_L")
                assert copy(ui, display) == "x" + source.decode()
                nav = detach("Navigator", "drag-detach")
                X.XMoveWindow(d, nav, 1600, 120)
                X.XSetInputFocus(d, nav, 2, 0)
                X.XFlush(d)
                time.sleep(1)
                handle = point(shot(nav, "drag-handle"), "Drag to dock")
                target_image = shot(primary, "drag-target")
                target = point(target_image, "Companion" if args.drag_group else "Dock back here")
                start = absolute(nav, *handle)
                destination = absolute(primary, *target)

                def motion(x, y):
                    XT.XTestFakeMotionEvent(d, -1, x, y, 0)
                    X.XFlush(d)
                    time.sleep(.07)

                def button(down):
                    XT.XTestFakeButtonEvent(d, 1, down, 0)
                    X.XFlush(d)
                    time.sleep(.2)

                def pixel(path, x, y):
                    return sp.check_output(
                        ["convert", path, "-format", f"%[pixel:p{{{x},{y}}}]", "info:"],
                        text=True,
                    )

                def drag(end, cancel=False, highlight=False):
                    X.XSetInputFocus(d, nav, 2, 0)
                    motion(*start)
                    button(1)
                    try:
                        for step in range(1, 21):
                            motion(start[0]+(end[0]-start[0])*step//20,
                                   start[1]+(end[1]-start[1])*step//20)
                        if highlight:
                            # Capture before release. The original dock slot is
                            # tinted while the pointer is over it.
                            over = shot(primary, "drag-over-highlight")
                            sample_x, sample_y = target[0] + 100, target[1] + 200
                            assert pixel(over, sample_x, sample_y) != pixel(
                                target_image, sample_x, sample_y
                            ), "Dock target did not highlight during drag"
                        if cancel:
                            ui.key("Escape")
                            time.sleep(.4)
                    finally:
                        button(0)
                    time.sleep(1)

                if args.drag_group:
                    drag(destination)
                else:
                    drag(destination, cancel=True)
                    find("qt — Navigator · project-first")
                    shot(nav, "drag-cancelled")
                    drag(absolute(primary, 500, 250))
                    find("qt — Navigator · project-first")
                    shot(primary, "drag-missed")
                    drag(destination, highlight=True)
                find("qt — Navigator · project-first", present=False)
                docked = shot(primary, "drag-docked")
                if args.drag_group:
                    tsv = sp.check_output(["tesseract", docked, "stdout", "--psm", "11", "tsv"],
                                          text=True, stderr=sp.DEVNULL)
                    words = list(csv.DictReader(io.StringIO(tsv), delimiter="\t"))
                    nav_tabs = [r for r in words if r["text"].strip().lower() == "navigator"
                                and int(r["top"]) < 95]
                    assert len(nav_tabs) == 1 and int(nav_tabs[0]["left"]) > 930, nav_tabs
                    # The dropped tab must be selected, so its file list appears
                    # in the destination group without another click.
                    files = [r for r in words if r["text"].strip().lower() == "files"
                             and int(r["left"]) > 930 and int(r["top"]) > 95]
                    assert files, "Navigator content not selected in destination group"
                X.XSetInputFocus(d, primary, 2, 0)
                click(primary, 500, 250)
                ui.key("a", "Control_L")
                assert copy(ui, display) == "x" + source.decode()
                assert (project / "Harbor.rs").read_bytes() == source
                assert app.poll() is None
                if args.drag_group:
                    # Check the live draft above, then save and close normally so
                    # the layout has an ordinary persistence boundary.
                    ui.key("s", "Control_L")
                    deadline = time.monotonic() + 10
                    while (project / "Harbor.rs").read_bytes() != b"x" + source and time.monotonic() < deadline:
                        time.sleep(.1)
                    assert (project / "Harbor.rs").read_bytes() == b"x" + source
                    close_window(d, primary)
                    app.wait(timeout=15)
                    assert app.returncode == 0, app.returncode
                    with child([binary, "--cwd", project, "--no-extensions"], cwd=project, env=env) as restart:
                        primary = window(display, restart)
                        ui = Desktop(d, primary)
                        time.sleep(2)
                        restored = shot(primary, "drag-group-restarted")
                        tsv = sp.check_output(["tesseract", restored, "stdout", "--psm", "11", "tsv"],
                                              text=True, stderr=sp.DEVNULL)
                        rows = list(csv.DictReader(io.StringIO(tsv), delimiter="\t"))
                        def header(name):
                            return [r for r in rows if r["text"].strip().lower() == name
                                    and int(r["top"]) < 95]
                        companion, navigator = header("companion"), header("navigator")
                        assert len(companion) == len(navigator) == 1, (companion, navigator)
                        assert 930 < int(companion[0]["left"]) < int(navigator[0]["left"]), (companion, navigator)
                        assert abs(int(companion[0]["top"]) - int(navigator[0]["top"])) < 15
                        assert (project / "Harbor.rs").read_bytes() == b"x" + source
                        assert restart.poll() is None
                    print("PASS drag-group survives normal save and restart in Companion → Navigator order")
                print("PASS native drag-group, selected unique Navigator, retained unsaved editor"
                      if args.drag_group else
                      "PASS native drag-back, Escape and miss, retained unsaved editor", fingerprint(binary))
                return

            nav = detach("Navigator", "01-navigator")
            # Keep the detached window clear of the primary editor's left side.
            X.XMoveWindow(d, nav, 920, 70)
            X.XFlush(d)
            shot(nav, "02-navigator-window")
            click_text(nav, "03-navigator-files", "Harbor.rs")
            shot(primary, "04-editor-open")
            X.XSetInputFocus(d, primary, 2, 0)
            click(primary, 500, 250)
            ui.key("Home", "Control_L")
            ui.key("x")
            time.sleep(.6)
            ui.key("a", "Control_L")
            assert copy(ui, display) == "x" + source.decode()
            ui.key("Home", "Control_L")
            shot(primary, "05-unsaved")
            click_text(nav, "06-before-dock", "Dock back")
            find("qt — Navigator · project-first", present=False)
            click(primary, 500, 250)
            ui.key("a", "Control_L")
            assert copy(ui, display) == "x" + source.decode()
            ui.key("Home", "Control_L")
            shot(primary, "07-docked")
            threads = detach("Threads", "08-threads")
            X.XMoveWindow(d, threads, 920, 70)
            X.XFlush(d)
            shot(threads, "09-threads-window")
            close_window(d, primary)
            confirm = shot(primary, "09b-primary-close-confirm")
            point(confirm, "Cancel")  # A dirty primary must ask before closing.
            find("qt — Threads · project-first")
            click(primary, *point(confirm, "Cancel"))
            assert app.poll() is None
            find("qt — Threads · project-first")
            X.XSetInputFocus(d, primary, 2, 0)
            click(primary, 500, 250)
            ui.key("a", "Control_L")
            assert copy(ui, display) == "x" + source.decode()
            shot(primary, "09c-cancel-close")
            close_window(d, threads)
            find("qt — Threads · project-first", present=False)
            assert app.poll() is None
            find("qt — project-first")
            X.XSetInputFocus(d, primary, 2, 0)
            click(primary, 500, 250)
            ui.key("a", "Control_L")
            assert copy(ui, display) == "x" + source.decode()
            shot(primary, "10-primary-after-close")
            def command(query, name):
                X.XSetInputFocus(d, primary, 2, 0)
                ui.key("k", "Control_L")
                time.sleep(.4)
                for char in query.lower():
                    ui.key("space" if char == " " else char)
                    time.sleep(.035)
                shot(primary, name)
                ui.key("Return")
                time.sleep(1)

            command("Open Threads in separate window", "11-palette-open-threads")
            reopened = find("qt — Threads · project-first")
            X.XMoveWindow(d, reopened, 920, 70)
            X.XFlush(d)
            time.sleep(.6)
            X.XSetInputFocus(d, primary, 2, 0)
            command("Dock Threads back", "12-palette-dock-threads")
            find("qt — Threads · project-first", present=False)
            assert app.poll() is None
            click(primary, 500, 250)
            ui.key("a", "Control_L")
            assert copy(ui, display) == "x" + source.decode()
            shot(primary, "13-primary-after-palette")
            assert (project / "Harbor.rs").read_bytes() == source
    print("PASS detached Navigator and Threads, retained unsaved editor, unchanged disk", fingerprint(binary))


if __name__ == "__main__":
    main()
