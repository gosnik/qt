#!/usr/bin/env python3
"""Verify workspace overview recents on private Xvfb with disposable files."""
import argparse
from contextlib import ExitStack
import csv
import difflib
import io
import json
import os
from pathlib import Path
import subprocess as sp
import tempfile
import time

from qt_xvfb import Desktop, child, fingerprint, private_display, window


def check(binary, output):
    output.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="qt-recents-") as tmp, private_display(60) as (display, d):
        root = Path(tmp)
        home, project = root / "agent", root / "project-first"
        home.mkdir()
        project.mkdir()
        first, second = project / "beacon.rs", project / "harbor.rs"
        first.write_text("pub fn beacon() {}\n")
        second.write_text("pub fn harbor() {}\n")
        env = dict(HOME=tmp, PATH=os.environ["PATH"], QT_CODING_AGENT_DIR=str(home),
                   DISPLAY=display, XDG_RUNTIME_DIR=tmp, WGPU_BACKEND="vulkan")
        with (output / "app.log").open("w") as log, ExitStack() as process:
            def launch(*extra):
                app = process.enter_context(child([binary, "--cwd", project, "--no-extensions", *extra],
                                                   cwd=project, env=env, stderr=log))
                win = window(display, app)
                time.sleep(1.5)
                return win, Desktop(d, win)

            win, ui = launch()

            def shot(name):
                time.sleep(.8)
                path = output / (name + ".png")
                sp.run(["import", "-display", display, "-window", hex(win), path], check=True)
                return path

            def rows(path):
                data = sp.check_output(["tesseract", path, "stdout", "--psm", "11", "tsv"],
                                       text=True, stderr=sp.DEVNULL)
                return [r for r in csv.DictReader(io.StringIO(data), delimiter="\t") if r["text"].strip()]

            def locate(path, label, region=(0, 0, 1320, 880)):
                x, y, w, h = region
                normalize = lambda s: "".join(c for c in s.lower() if c.isalnum())
                tokens = [r for r in rows(path) if x <= int(r["left"]) < x+w
                          and y <= int(r["top"]) < y+h]
                target = [normalize(word) for word in label.split()]
                found = [tokens[i] for i in range(len(tokens) - len(target) + 1)
                         if [normalize(r["text"]) for r in tokens[i:i+len(target)]] == target]
                if not found and label.endswith(".rs"):
                    found = [r for r in tokens if difflib.SequenceMatcher(
                        None, normalize(r["text"]), normalize(label)).ratio() >= .8]
                assert found, (label, path)
                r = found[0]
                return int(r["left"]) + int(r["width"]) // 2, int(r["top"]) + int(r["height"]) // 2

            def click(path, label, region=(0, 0, 1320, 880)):
                ui.click(*locate(path, label, region))
                time.sleep(.5)

            def close_tab(path, label):
                x, y = locate(path, label, (270, 85, 655, 55))
                # Each file tab has an adjacent close control on its right.
                r = next(r for r in rows(path) if int(r["left"]) <= x < int(r["left"]) + int(r["width"])
                         and int(r["top"]) <= y < int(r["top"]) + int(r["height"]))
                ui.click(int(r["left"]) + int(r["width"]) + 14, y)
                time.sleep(.6)

            initial = shot("initial")
            click(initial, "beacon.rs", (0, 0, 270, 850))
            opened = shot("first-open")
            click(opened, "harbor.rs", (0, 0, 270, 850))
            opened = shot("both-open")
            close_tab(opened, "harbor.rs")
            remaining = shot("one-open")
            close_tab(remaining, "beacon.rs")
            overview = shot("overview")
            text = sp.check_output(["tesseract", overview, "stdout", "--psm", "11"],
                                   text=True, stderr=sp.DEVNULL).lower()
            assert "resume where you left off" in text and "recent documents" in text, text
            ui.key("F4", "Alt_L")
            time.sleep(2)
            process.close()
            win, ui = launch()
            restored = shot("restarted")
            text = sp.check_output(["tesseract", restored, "stdout", "--psm", "11"],
                                   text=True, stderr=sp.DEVNULL).lower()
            assert "resume where you left off" in text and "recent documents" in text, text
            second.unlink()
            click(restored, "harbor.rs", (270, 80, 655, 770))
            missing = shot("missing")
            assert not second.exists(), "Missing file was recreated"
            message = sp.check_output(["tesseract", missing, "stdout", "--psm", "11"],
                                      text=True, stderr=sp.DEVNULL).lower()
            assert "could not reopen harbor" in message or "no such file" in message, message
            click(missing, "Find another file", (270, 80, 655, 770))
            palette = shot("palette")
            # Restrict OCR to the modal, excluding the overview and file tree behind it.
            modal = sp.check_output(["convert", palette, "-crop", "520x190+400+75", "+repage", "png:-"])
            listing = sp.check_output(["tesseract", "stdin", "stdout", "--psm", "6"], input=modal,
                                      stderr=sp.DEVNULL).decode().lower()
            assert "beacon.rs" in listing and "harbor.rs" not in listing, listing
            assert not second.exists()
            ui.key("Escape")
            ui.key("F4", "Alt_L")
            time.sleep(2)
            process.close()
            win, ui = launch("--no-session")
            ephemeral = shot("no-session")
            text = sp.check_output(["tesseract", ephemeral, "stdout", "--psm", "11"],
                                   text=True, stderr=sp.DEVNULL).lower()
            assert "recent documents" not in text and "resume where you left off" not in text, text
        (output / "observations.json").write_text(json.dumps({
            "binary": fingerprint(binary), "display": "private Xvfb",
            "checks": ["close two tabs", "overview and recents survive restart",
                       "missing file not recreated; error visible", "palette excludes missing file",
                       "no-session ignores recents"]
        }, indent=2) + "\n")
    print("PASS overview and recent documents")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("output", type=Path)
    args = parser.parse_args()
    check(args.binary.resolve(strict=True), args.output.resolve())
