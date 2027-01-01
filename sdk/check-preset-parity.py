#!/usr/bin/env python3
"""Exercise independent built-in layouts, reset and theme contrast on private Xvfb."""
import argparse
import csv
import io
import json
import os
from pathlib import Path
import subprocess as sp
import tempfile
import time

from PIL import Image
from qt_xvfb import Desktop, X, XT, child, fingerprint, private_display, window


def contrast(a, b):
    def luminance(rgb):
        v = [x / 255 for x in rgb]
        v = [x / 12.92 if x <= .04045 else ((x + .055) / 1.055) ** 2.4 for x in v]
        return sum(x * y for x, y in zip(v, (.2126, .7152, .0722)))
    x, y = sorted((luminance(a), luminance(b)))
    return (y + .05) / (x + .05)


def check(binary, out):
    out.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="qt-preset-parity-") as tmp, private_display(60) as (display, d):
        root = Path(tmp)
        home, project = root / "agent", root / "project-first"
        home.mkdir()
        project.mkdir()
        source = project / "Harbor.md"
        original = b"# Harbor\n\nA quiet crossing.\n"
        source.write_bytes(original)
        env = dict(HOME=tmp, PATH=os.environ["PATH"], QT_CODING_AGENT_DIR=str(home),
                   DISPLAY=display, XDG_RUNTIME_DIR=tmp, WGPU_BACKEND="vulkan", PI_OFFLINE="1")
        with (out / "app.log").open("w") as log, child(
            [binary, "--cwd", project, "--no-extensions"], cwd=project, env=env, stderr=log
        ) as app:
            ui = Desktop(d, window(display, app))
            time.sleep(2)

            def shot(name):
                time.sleep(.65)
                path = out / (name + ".png")
                sp.run(["import", "-display", display, "-window", hex(ui.win), path], check=True)
                return path

            def chord(key):
                ctrl = X.XKeysymToKeycode(d, X.XStringToKeysym(b"Control_L"))
                XT.XTestFakeKeyEvent(d, ctrl, 1, 0)
                X.XFlush(d)
                time.sleep(.12)
                ui.key(key)
                time.sleep(.18)
                XT.XTestFakeKeyEvent(d, ctrl, 0, 0)
                X.XFlush(d)
                time.sleep(.25)

            def words(path):
                data = sp.check_output(["tesseract", path, "stdout", "--psm", "11", "tsv"],
                                       text=True, stderr=sp.DEVNULL)
                return [r for r in csv.DictReader(io.StringIO(data), delimiter="\t") if r["text"].strip()]

            def locate(path, word, top=0, bottom=1000, left=0, right=1320):
                rows = [r for r in words(path) if r["text"].lower().strip(".,:") == word.lower()
                        and top <= int(r["top"]) < bottom and left <= int(r["left"]) < right]
                assert rows, (path, word)
                r = rows[0]
                return int(r["left"]) + int(r["width"]) // 2, int(r["top"]) + int(r["height"]) // 2

            def command(name, slug, keyboard=True):
                chord("k")
                for c in name.lower():
                    ui.key("space" if c == " " else c)
                    time.sleep(.035)
                path = shot("palette-" + slug)
                point = locate(path, name.split()[0], 140, 600, 350, 1000)
                if keyboard:
                    ui.key("Return")
                else:
                    ui.click(*point)
                time.sleep(.8)

            def layout():
                files = list((home / "layouts/egui").glob("*.json"))
                assert len(files) == 1, files
                return json.loads(files[0].read_text())

            def semantic(obj):
                if isinstance(obj, dict):
                    return {k: semantic(v) for k, v in obj.items()
                            if k not in ("rect", "viewport", "window_state", "focused_surface", "hovered_leaf", "focused_leaf")}
                if isinstance(obj, list):
                    return [semantic(v) for v in obj]
                return obj

            def reset():
                ui.click(1260, 25)
                path = shot("layout-menu")
                ui.click(*locate(path, "Reset"))
                time.sleep(.8)
                shot("reset-visible")

            def drag(x, y, xx, yy):
                XT.XTestFakeMotionEvent(d, -1, x, y, 0)
                X.XFlush(d)
                time.sleep(.15)
                XT.XTestFakeButtonEvent(d, 1, 1, 0)
                X.XFlush(d)
                for i in range(1, 21):
                    XT.XTestFakeMotionEvent(d, -1, x + (xx-x)*i//20, y + (yy-y)*i//20, 0)
                    X.XFlush(d)
                    time.sleep(.025)
                XT.XTestFakeButtonEvent(d, 1, 0, 0)
                X.XFlush(d)
                time.sleep(1)

            def fractions(obj):
                if isinstance(obj, dict):
                    for k, v in obj.items():
                        if k in ("Horizontal", "Vertical") and isinstance(v, dict) and "fraction" in v:
                            yield v["fraction"]
                        yield from fractions(v)
                elif isinstance(obj, list):
                    for v in obj:
                        yield from fractions(v)

            # Keep an actual selection through keyboard Focus and Escape.
            initial = shot("initial")
            import runpy
            runpy.run_path(str(Path(__file__).with_name("measure-editor.py")))["palette"](ui, "Harbor")
            time.sleep(.6)
            shot("opened")
            ui.click(500, 220)
            ui.key("Home", "Control_L")
            ui.key("End", "Shift_L")
            command("Focus", "focus")
            focused = shot("focused")
            ui.key("Escape")
            shot("focus-return")
            # Create distinct resized layouts for each non-Focus preset.
            names = [("Develop", "Develop", (270, 400, 330, 400)),
                     ("Compose", "Write", (251, 400, 310, 400)),
                     ("Plan", "Plan", (568, 400, 630, 400)),
                     ("Research", "Research", (343, 400, 390, 400)),
                     ("Review", "Review", (766, 400, 820, 400)),
                     ("Focus", "Focus", None)]
            for label, key, divider in names:
                command(label, key.lower())
                assert layout()["selected"] == key, (label, layout()["selected"])
                before = layout()["trees"].get(key)
                if divider:
                    drag(*divider)
                    after = layout()["trees"][key]
                    assert list(fractions(before)) != list(fractions(after)), (key, list(fractions(before)), list(fractions(after)))
                shot("custom-" + key)
            resets = {}
            for label, key, _ in names:
                command(label, "reset-" + key.lower())
                before = layout()["trees"]
                reset()
                after = layout()["trees"]
                # The selected tree may already have been rebuilt by the next frame.
                assert all(semantic(before[k]) == semantic(after[k]) for k in before if k != key), key
                if key != "Focus":
                    assert list(fractions(before[key])) != list(fractions(after[key])), key
                resets[key] = {"other_presets_preserved": True,
                               "before_fractions": list(fractions(before[key])),
                               "after_fractions": list(fractions(after.get(key)))}
            command("Develop", "contrast-develop")
            ui.click(1260, 25)
            shot("theme-menu")
            ui.key("Escape")
            # Theme command uses the same setting as the header checkbox.
            pairs = {}
            for theme in ("light", "dark"):
                command("Switch to " + theme + " theme", theme)
                shot("theme-" + theme)
                assert layout()["light"] == (theme == "light"), (theme, layout()["light"])
                # Measure dominant solid foreground/background in the editor text region.
                image = Image.open(out / ("theme-" + theme + ".png")).convert("RGB")
                crop = image.crop((310, 180, 900, 320))
                colors = sorted(crop.getcolors(crop.width * crop.height), reverse=True)
                bg = colors[0][1]
                fg = next((c for n, c in colors[1:] if n >= 12 and contrast(c, bg) >= 3), None)
                assert fg, (theme, colors[:12])
                ratio = contrast(fg, bg)
                assert ratio >= 4.5, (theme, fg, bg, ratio)
                pairs[theme] = {"background": bg, "foreground": fg, "contrast": round(ratio, 2)}
            assert source.read_bytes() == original
            (out / "observations.json").write_text(json.dumps({
                "binary": fingerprint(binary), "resets": resets, "contrast_samples": pairs,
                "keyboard": "Ctrl+K, type, Enter, Escape", "source_unchanged": True,
                "limitations": "Pixel samples cover editor colors only, not all UI states."
            }, indent=2) + "\n")
    print("PASS six presets, independent reset, keyboard and theme samples")


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("binary", type=Path)
    p.add_argument("output", type=Path)
    a = p.parse_args()
    check(a.binary.resolve(strict=True), a.output.resolve())
