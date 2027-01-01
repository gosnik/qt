#!/usr/bin/env python3
"""Exercise passage margin review on a private Xvfb desktop and loopback provider."""
import argparse
import json
import os
from pathlib import Path
import runpy
import shutil
import subprocess
import sys
import time

from qt_xvfb import X, XT

editor = runpy.run_path(str(Path(__file__).with_name("measure-editor.py")))
parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("binary", type=Path)
parser.add_argument("output", type=Path)
parser.add_argument("--project", type=Path, default=Path("target/redesign/project-first"))
parser.add_argument("--reject", action="store_true", help="Accept the first edit, reject the second and restore the original bytes")
parser.add_argument("--image", action="store_true", help="Exercise a private Markdown image destination")
args = parser.parse_args()
args.output.mkdir(parents=True, exist_ok=True)
requests = []


def respond(handler):
    if handler.path != "/v1/chat/completions":
        handler.send_error(404)
        return
    requests.append(json.loads(handler.rfile.read(int(handler.headers["Content-Length"]))))
    handler.send_response(200)
    handler.send_header("Content-Type", "text/event-stream")
    handler.end_headers()
    passage = requests[-1]["messages"][-1]["content"].rsplit("\n\n", 1)[-1]
    rewritten = passage + (" " if globals().get("selected_passage", "").endswith(" ") else "")
    rewritten = rewritten.replace("Astra", "Mara").replace("lamps", "lights")
    data = json.dumps({"choices": [{"delta": {"content": rewritten}}]})
    handler.wfile.write(("data: " + data + "\n\n").encode())
    handler.wfile.write(b'data: {"choices":[{"delta":{},"finish_reason":"stop"}]}\n\ndata: [DONE]\n\n')


editor["Stream"].do_POST = respond
fixture = editor["desktop"].__wrapped__.__globals__["fixture"]


def copied_fixture(root, port, source):
    home = fixture(root, port, source)
    shutil.copytree(args.project, root / "project-first", dirs_exist_ok=True)
    return home


editor["desktop"].__wrapped__.__globals__["fixture"] = copied_fixture
with editor["desktop"](args.binary.resolve(), 60) as (ui, display, _, root):
    # Copy the complete project into the disposable desktop's private home.
    project = root / "project-first"
    path = project / "Breakwater.md"
    original = (args.project / "Breakwater.md").read_bytes()
    assert path.read_bytes() == original
    image_markup = b'![lamps](private/NEVER-PATH.png "NEVER-TITLE")'
    if args.image:
        assert b"lamps" in original
        original = original.replace(b"lamps", image_markup, 1)
        path.write_bytes(original)
    editor["palette"](ui, "Breakwater")
    def key(name, modifier=None):
        ui.key(name, modifier)
        time.sleep(.2)
    def click(x, y):
        ui.click(x, y)
        time.sleep(.3)
    def control(name, modifier=None):
        code = X.XKeysymToKeycode(ui.d, X.XStringToKeysym(b"Control_L"))
        XT.XTestFakeKeyEvent(ui.d, code, 1, 0)
        X.XFlush(ui.d)
        time.sleep(.1)
        key(name, modifier)
        XT.XTestFakeKeyEvent(ui.d, code, 0, 0)
        X.XFlush(ui.d)
        time.sleep(.3)
    def capture(name):
        time.sleep(.6)
        subprocess.run(["import", "-display", display, "-window", hex(ui.win),
                        args.output / f"{name}.png"], check=True)
    def selected():
        control("c")
        return subprocess.check_output(
            [sys.executable, "-c", "import tkinter as tk;r=tk.Tk();r.withdraw();print(r.clipboard_get(),end='')"],
            env=dict(DISPLAY=display, HOME=str(root), PATH=os.environ["PATH"]),
        ).decode()
    capture("opened")
    click(430, 265)
    key("Home")
    key("End", "Shift_L")
    passage = selected()
    selected_passage = passage
    assert "Astra" in passage and "lamps" in passage, repr(passage)
    control("m", "Shift_L")
    capture("review")

    click(871, 218)
    click(926, 410)
    deadline = time.monotonic() + 8
    while not requests and time.monotonic() < deadline:
        time.sleep(.1)
    capture("answer")
    assert len(requests) == 1
    assert requests[0]["messages"][-1]["content"].endswith(passage.rstrip())
    if args.image:
        payload = json.dumps(requests[0], ensure_ascii=False)
        assert "lamps" in requests[0]["messages"][-1]["content"]
        assert all(s not in payload for s in ("NEVER-PATH", "NEVER-TITLE", "private/"))
    names = [t["function"]["name"] for t in requests[0].get("tools", [])]
    assert not any(n in names for n in ("edit", "write", "bash")), names
    click(891, 266)
    capture("accepted")
    if args.reject:
        def saved(expected):
            key("s", "Control_L")
            deadline = time.monotonic() + 8
            while path.read_bytes() != expected and time.monotonic() < deadline:
                time.sleep(.1)
            assert path.read_bytes() == expected, path.read_bytes()[:220]

        click(954, 369)
        capture("rejected")
        region = subprocess.check_output(["convert", args.output / "rejected.png",
            "-crop", "404x440+855+70", "+repage", "-resize", "200%", "png:-"])
        labels = subprocess.check_output(["tesseract", "stdin", "stdout", "--psm", "6"],
            input=region, stderr=subprocess.DEVNULL).decode().lower()
        assert "accepted" in labels and "rejected" in labels, labels
        saved(original.replace(b"Astra", b"Mara", 1))
        click(933, 393)
        capture("undo-accepted")
        saved(original)
        assert len(requests) == 1
        print("PASS: accepted one edit, rejected another, undo restored exact manuscript.")
        sys.exit(0)
    click(891, 360)
    capture("accepted-two")
    if args.image:
        key("s", "Control_L")
        accepted = original.replace(b"Astra", b"Mara", 1).replace(b"![lamps]", b"![lights]", 1)
        deadline = time.monotonic() + 6
        while path.read_bytes() != accepted and time.monotonic() < deadline:
            time.sleep(.1)
        assert path.read_bytes() == accepted, repr(path.read_bytes()[:220])
    # Undo the latest acceptance, then the first.
    click(952, 392)
    capture("undo-one")
    click(932, 399)  # Undo first acceptance as well.
    capture("undo-two")
    if args.image:
        key("s", "Control_L")
        deadline = time.monotonic() + 6
        while path.read_bytes() != original and time.monotonic() < deadline:
            time.sleep(.1)
        assert path.read_bytes() == original
        assert image_markup in path.read_bytes(), repr(path.read_bytes()[:220])
    click(891, 282)  # Re-accept the first change.
    capture("before-stale")
    click(420, 265)
    key("x")
    capture("stale")
    click(891, 368)  # Stale second suggestion must not apply.
    capture("stale-click")
    click(924, 457)  # Return to writing.
    capture("dismissed")
    click(420, 265)
    key("a", "Control_L")
    capture("returned")
    written = selected()
    assert "Mara was halfwaxy down the breakwater when the lamps went out." in written, written[:200]
    assert (args.project / "Breakwater.md").read_bytes() == (
        original.replace(image_markup, b"lamps", 1) if args.image else original
    )
    assert len(requests) == 1
    print("PASS: loopback rewrite, two approvals, undo twice, stale refusal; one request.")
