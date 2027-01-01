#!/usr/bin/env python3
"""Check selected prose against an isolated local endpoint on private Linux X11."""
import argparse
import csv
import io
import ctypes
import json
import os
from pathlib import Path
import runpy
import subprocess
import sys
import time

from qt_xvfb import X, XT

editor = runpy.run_path(str(Path(__file__).with_name("measure-editor.py")))
parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("binary", type=Path)
parser.add_argument("output", type=Path)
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
    handler.wfile.write(
        b'data: {"choices":[{"delta":{"content":"Consider the light on the water."}}]}\n\n'
        b'data: {"choices":[{"delta":{},"finish_reason":"stop"}]}\n\ndata: [DONE]\n\n'
    )


editor["Stream"].do_POST = respond
with editor["desktop"](args.binary.resolve(), 60) as (ui, display, _, root):
    path = root / "project-first/article.md"
    source = Path("crates/qt-novel/tests/fixtures/outline-breakwater.md").read_bytes()
    original = "Zoë [à](hidden-target) **l’aube**\n\n".encode() + source
    path.write_bytes(original)
    editor["palette"](ui, "article")
    editor["palette"](ui, "compose")

    def capture(name):
        time.sleep(.6)
        subprocess.run(["import", "-display", display, "-window", hex(ui.win),
                        args.output / f"{name}.png"], check=True)
        assert path.read_bytes() == original
        assert not (path.parent / "novel.json").exists()

    def key(name, modifier=None):
        ui.key(name, modifier)
        time.sleep(.19)

    def click(x, y):
        ui.click(x, y)
        time.sleep(.25)

    def button(label):
        image = args.output / "controls.png"
        subprocess.run(["import", "-display", display, "-window", hex(ui.win), image], check=True)
        width = int(subprocess.check_output(["identify", "-format", "%w", image]))
        offset = max(0, width - 435)
        crop = subprocess.check_output(
            ["convert", image, "-crop", f"435x510+{offset}+0", "-resize", "200%", "png:-"])
        tsv = subprocess.check_output(
            ["tesseract", "stdin", "stdout", "--psm", "11", "tsv"], input=crop,
            stderr=subprocess.DEVNULL).decode()
        words = [r for r in csv.DictReader(io.StringIO(tsv), delimiter="\t") if r["text"].strip()]
        norm = lambda s: "".join(c for c in s.lower() if c.isalnum())
        wanted = norm(label)
        for i in range(len(words)):
            for n in range(1, min(7, len(words)-i)+1):
                part = words[i:i+n]
                if max(int(r["top"]) for r in part)-min(int(r["top"]) for r in part) > 36:
                    continue
                if norm(" ".join(r["text"] for r in part)) == wanted:
                    x = (min(int(r["left"]) for r in part) +
                         max(int(r["left"])+int(r["width"]) for r in part))//4 + offset
                    y = (min(int(r["top"]) for r in part) +
                         max(int(r["top"])+int(r["height"]) for r in part))//4
                    click(x, y)
                    return
        # Toolbar controls and the reading footer may be outside the dialog crop.
        tsv = subprocess.check_output(
            ["tesseract", image, "stdout", "--psm", "11", "tsv"],
            stderr=subprocess.DEVNULL, text=True)
        words = [r for r in csv.DictReader(io.StringIO(tsv), delimiter="\t") if r["text"].strip()]
        for i in range(len(words)):
            for n in range(1, min(7, len(words)-i)+1):
                part = words[i:i+n]
                if max(int(r["top"]) for r in part)-min(int(r["top"]) for r in part) > 18:
                    continue
                if norm(" ".join(r["text"] for r in part)) == wanted:
                    click((min(int(r["left"]) for r in part) +
                           max(int(r["left"])+int(r["width"]) for r in part))//2,
                          (min(int(r["top"]) for r in part) +
                           max(int(r["top"])+int(r["height"]) for r in part))//2)
                    return
        raise AssertionError(f"Missing {label}: {image}")

    def control(name, modifier=None):
        code = X.XKeysymToKeycode(ui.d, X.XStringToKeysym(b"Control_L"))
        XT.XTestFakeKeyEvent(ui.d, code, 1, 0)
        X.XFlush(ui.d)
        time.sleep(.1)
        key(name, modifier)
        XT.XTestFakeKeyEvent(ui.d, code, 0, 0)
        X.XFlush(ui.d)
        time.sleep(.3)

    def selected():
        control("c")
        return subprocess.check_output(
            [sys.executable, "-c", "import tkinter as tk;r=tk.Tk();r.withdraw();"
             "print(r.clipboard_get(),end='')"],
            env=dict(DISPLAY=display, HOME=str(root), PATH=os.environ["PATH"]),
        ).decode()

    button("View")
    button("Autosave")
    key("Escape")
    click(344, 214)
    key("Home", "Control_L")
    key("x")
    key("Home", "Control_L")
    key("End", "Shift_L")
    control("m", "Shift_L")
    capture("keyboard")
    button("Cancel")
    passage = "xZoë à l’aube"
    assert selected() == passage and not requests

    X.XResizeWindow(ui.d, ctypes.c_ulong(ui.win), 980, 720)
    X.XFlush(ui.d)
    capture("selection")
    button("Review passage")
    key("a", "Control_L")
    for letter in "voice":
        key(letter)
    button("Assistant Project tools")
    button("Fiction attached excerpts only")
    button("Preview request")
    capture("preview")
    assert not requests
    button("Send for review")
    deadline = time.monotonic() + 5
    while not requests and time.monotonic() < deadline:
        time.sleep(.05)
    capture("answer")
    assert len(requests) == 1
    payload = requests[0]
    assert not payload.get("tools")
    assert [m["role"] for m in payload["messages"]] == ["system", "user"]
    assert payload["messages"][1]["content"] == (
        "Editorial review only. Do not edit the document.\nvoice\n\n" + passage
    )
    assert "hidden-target" not in str(payload) and "Astra" not in str(payload)
    button("Return to writing")
    assert selected() == passage
    control("m", "Shift_L")
    click(287, 202)
    key("y")
    capture("stale")
    assert len(requests) == 1
    print("Cancellation, selection, one exact Fiction request, return and disk bytes passed.")
