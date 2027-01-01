"""Exercise selectable assistant prose and local source jumps on a private X server."""
import argparse
import csv
import io
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import time

from qt_xvfb import Desktop, X, XT, child, private_display, window


def run(binary, output):
    output.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory() as folder, private_display(60) as (display, d):
        root = Path(folder)
        project, home = root / "project-first", root / "home"
        project.mkdir()
        home.mkdir()
        target = project / "Notes.md"
        target.write_text("one\ntwo\nthree\nfour\n")
        outside = root / "outside.md"
        outside.write_text("private\n")
        session = root / "reply.jsonl"
        stamp = "2026-12-29T00:00:00.000Z"
        text = "Harbour signal\n\n[Notes](Notes.md#L3) and [outside](../outside.md#L1)"
        rows = [
            dict(type="session", version=3, id="link-test", timestamp=stamp, cwd=str(project)),
            dict(type="message", id="reply", parentId=None, timestamp=stamp,
                 message=dict(role="assistant", content=[dict(type="text", text=text)], stopReason="stop")),
        ]
        session.write_text("".join(json.dumps(row) + "\n" for row in rows))
        env = dict(HOME=folder, PATH=os.environ["PATH"], DISPLAY=display,
                   QT_CODING_AGENT_DIR=str(home), XDG_RUNTIME_DIR=folder,
                   WGPU_BACKEND="vulkan", WINIT_X11_SCALE_FACTOR="1")
        with child([str(binary), "--cwd", str(project), "--no-extensions", "--session", str(session)],
                   cwd=root, env=env) as app:
            ui = Desktop(d, window(display, app))
            X.XResizeWindow(d, ui.win, 1320, 990)
            X.XFlush(d)
            time.sleep(1)
            ui.click(1036, 105)

            def capture(name):
                time.sleep(.65)
                path = output / f"{name}.png"
                subprocess.run(["import", "-display", display, "-window", hex(ui.win), path],
                               check=True)
                return path

            shot = capture("transcript")
            crop = subprocess.check_output([
                "convert", shot, "-crop", "390x450+930+135", "+repage",
                "-resize", "300%", "-colorspace", "gray", "-negate", "png:-",
            ])
            tsv = subprocess.check_output(
                ["tesseract", "stdin", "stdout", "--psm", "6", "tsv"],
                input=crop, stderr=subprocess.DEVNULL).decode()
            rows = [row for row in csv.DictReader(io.StringIO(tsv), delimiter="\t") if row["text"]]
            labels = [row["text"] for row in rows]
            assert labels.count("Open") == 1 and "line" in labels and "3" in labels, labels

            def point(label):
                row = rows[labels.index(label)]
                return (930 + (int(row["left"]) + int(row["width"]) // 2) // 3,
                        135 + (int(row["top"]) + int(row["height"]) // 2) // 3)

            ui.click(*point("Harbour"))
            ui.click(*point("Harbour"))
            capture("selection")

            def copy_text():
                control = X.XKeysymToKeycode(d, X.XStringToKeysym(b"Control_L"))
                XT.XTestFakeKeyEvent(d, control, 1, 0)
                X.XFlush(d)
                time.sleep(.15)
                ui.key("c")
                time.sleep(.15)
                XT.XTestFakeKeyEvent(d, control, 0, 0)
                X.XFlush(d)
                time.sleep(.2)
                return subprocess.check_output(
                    [sys.executable, "-c", "import tkinter as t; r=t.Tk(); r.withdraw(); print(r.clipboard_get())"],
                    env=env, text=True).strip()

            copied = copy_text()
            assert copied == "Harbour", copied
            ui.click(*point("Open"))
            capture("jump")
            assert copy_text() == "three"
            ui.key("x")
            time.sleep(.3)
            ui.key("s", "Control_L")
            capture("edited")
            assert target.read_bytes() == b"one\ntwo\nx\nfour\n", target.read_bytes()
            assert outside.read_bytes() == b"private\n"
            print("PASS selected prose, one allowed Open action and exact saved third-line edit")


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("binary", type=Path)
    parser.add_argument("output", type=Path)
    args = parser.parse_args()
    run(args.binary.resolve(), args.output.resolve())
