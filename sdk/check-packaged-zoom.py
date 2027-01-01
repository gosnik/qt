#!/usr/bin/env python3
"""Check packaged GUI zoom and font settings on a private Xvfb display."""
import argparse
import csv
import io
import json
import os
from pathlib import Path
import subprocess
import tempfile
import time

from qt_xvfb import Desktop, child, private_display, window


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("output", type=Path)
    args = parser.parse_args()
    binary = args.binary.resolve(strict=True)
    output = args.output.resolve()
    output.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="qt-packaged-zoom-") as tmp, private_display(60) as (display, d):
        root = Path(tmp)
        home, project = root / "agent", root / "project-first"
        home.mkdir()
        project.mkdir()
        settings = home / "settings.json"
        settings.write_text(json.dumps({"gui": {"zoom": 1.0}}))
        env = dict(HOME=tmp, PATH=os.environ["PATH"], QT_CODING_AGENT_DIR=str(home),
                   XDG_RUNTIME_DIR=tmp, DISPLAY=display, WGPU_BACKEND="vulkan")
        with child([binary, "--cwd", project, "--no-extensions"], env=env, cwd=project) as proc:
            ui = Desktop(d, window(display, proc))
            time.sleep(2)

            def shot(name):
                path = output / (name + ".png")
                subprocess.run(["import", "-display", display, "-window", hex(ui.win), path], check=True)

            def locate(label):
                image = subprocess.check_output(
                    ["import", "-display", display, "-window", hex(ui.win), "png:-"])
                data = subprocess.check_output(
                    ["tesseract", "stdin", "stdout", "--psm", "11", "tsv"],
                    input=image, stderr=subprocess.DEVNULL).decode()
                words = [row for row in csv.DictReader(io.StringIO(data), delimiter="\t")
                         if row["text"].strip()]
                needle = label.lower().split()
                for i in range(len(words) - len(needle) + 1):
                    part = words[i:i + len(needle)]
                    if [row["text"].lower() for row in part] == needle:
                        return (int(part[0]["left"]) + int(part[0]["width"]) // 2,
                                int(part[0]["top"]) + int(part[0]["height"]) // 2)
                raise AssertionError(f"Missing label: {label}")

            def gui():
                return json.loads(settings.read_text()).get("gui", {})

            # Open Settings through the actual chat command.
            ui.click(1036, 105)
            time.sleep(0.7)
            ui.click(1100, 750)
            ui.key("slash")
            for ch in "settings":
                ui.key(ch)
                time.sleep(0.08)
            ui.key("Return")
            time.sleep(1.5)
            ui.click(*locate("general"))
            time.sleep(1.5)
            assert gui().get("zoom", 1.0) == 1.0
            shot("100-percent")
            # The track endpoints correspond to the visible 100% layout.
            ui.click(950, 246)
            time.sleep(1.5)
            assert gui().get("zoom", 1.0) == 0.5, gui()
            shot("50-percent")
            ui.click(1034, 95)  # Reset remains visible at 50%.
            time.sleep(1.5)
            assert gui().get("zoom", 1.0) == 1.0, gui()
            ui.click(1047, 246)
            time.sleep(1.5)
            assert gui().get("zoom", 1.0) == 2.0, gui()
            shot("200-percent")
            ui.click(1080, 693)  # Reset remains visible at 200%.
            time.sleep(1.5)
            assert gui().get("zoom", 1.0) == 1.0, gui()
            shot("reset-from-200")

            def choose_font(x, y, name):
                ui.click(x, y)
                time.sleep(0.6)
                fx, fy = locate("Filter fonts")
                ui.click(fx + 30, fy)
                for ch in "dejavu":
                    ui.key(ch)
                    time.sleep(0.08)
                time.sleep(0.7)
                ui.click(*locate(name))
                time.sleep(1.5)

            choose_font(1100, 273, "DejaVu Sans")
            _, cy = locate("Code font")
            choose_font(1080, cy, "DejaVu Sans Mono")
            saved = gui()
            assert saved["fontFamily"] == "DejaVu Sans", saved
            assert saved["monoFontFamily"] == "DejaVu Sans Mono", saved
            assert saved.get("zoom", 1.0) == 1.0
            shot("fonts-saved")
    print("PASS: 50%, 100%, 200%, reset at both extremes, interface and code fonts")


if __name__ == "__main__":
    main()
