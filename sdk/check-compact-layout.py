#!/usr/bin/env python3
"""Exercise responsive Compose docking on an isolated Xvfb desktop."""
import argparse
import csv
import io
import json
import os
from pathlib import Path
import subprocess as sp
import tempfile
import time

from qt_xvfb import Desktop, X, child, fingerprint, private_display, window


def normalized(s):
    return "".join(c for c in s.lower() if c.isalnum())


def check(binary, cli, output):
    output.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="qt-compact-") as tmp, private_display(60) as (display, d):
        root = Path(tmp)
        home, project = root / "agent", root / "project-first"
        home.mkdir()
        project.mkdir()
        prose = project / "Harbor.md"
        original = "# Harbor\n\nA quiet crossing.\n"
        prose.write_text(original)
        env = dict(HOME=tmp, PATH=os.environ["PATH"], DISPLAY=display,
                   QT_CODING_AGENT_DIR=str(home), XDG_RUNTIME_DIR=tmp, WGPU_BACKEND="vulkan")

        def workbench(*args):
            return sp.check_output([cli, "workbench", *args], cwd=project, env=env, text=True).strip()

        package = root / "novelist.wspkg"
        pin = workbench("pack", Path("examples/workbenches/novelist").resolve(), package)
        workbench("install", package, pin)
        workbench("enable", pin)
        workbench("activate", pin, "graph.story.read", "layout.compose", "manuscript.ui")

        with (output / "app.log").open("w") as log, child(
            [binary, "--cwd", project, "--no-extensions"], cwd=project, env=env, stderr=log
        ) as app:
            win = window(display, app)
            ui = Desktop(d, win)
            time.sleep(2)

            def resize(width, height=880):
                import ctypes as C
                X.XResizeWindow.argtypes = [C.c_void_p, C.c_ulong, C.c_uint, C.c_uint]
                X.XResizeWindow(d, win, width, height)
                X.XFlush(d)
                time.sleep(1.5)

            def capture(label):
                time.sleep(.8)
                path = output / (label + ".png")
                sp.run(["import", "-display", display, "-window", hex(win), path], check=True)
                return path

            def words(path):
                data = sp.check_output(["tesseract", path, "stdout", "--psm", "11", "tsv"],
                                       text=True, stderr=sp.DEVNULL)
                return [r for r in csv.DictReader(io.StringIO(data), delimiter="\t") if r["text"].strip()]

            def find(path, *labels, bounds=None):
                rows = words(path)
                for r in rows:
                    x, y = int(r["left"]), int(r["top"])
                    if normalized(r["text"]) in {normalized(s) for s in labels} and (
                        bounds is None or bounds(x, y)
                    ):
                        return r
                raise AssertionError((path.name, labels, [(r["text"], r["left"], r["top"]) for r in rows]))

            def click(r):
                ui.click(int(r["left"]) + int(r["width"]) // 2, int(r["top"]) + int(r["height"]) // 2)
                time.sleep(.7)

            def layout_path():
                paths = list((home / "layouts/egui").glob("*.json"))
                assert len(paths) == 1, paths
                return paths[0]

            def splits():
                data = json.loads(layout_path().read_text())
                tree = data["trees"]["Write"]
                def walk(obj):
                    if isinstance(obj, dict):
                        for key, value in obj.items():
                            if key in ("Horizontal", "Vertical") and isinstance(value, dict) and "fraction" in value:
                                yield (key, value["fraction"])
                            yield from walk(value)
                    elif isinstance(obj, list):
                        for value in obj:
                            yield from walk(value)
                result = list(walk(tree))
                assert result, tree
                return result

            resize(1320)
            initial = capture("01-initial")
            # Open the plain Markdown document in the file navigator.
            click(find(initial, "Harbor.md", bounds=lambda x, y: x < 300))
            ui.key("k", "Control_L")
            time.sleep(.6)
            for key in "compose":
                ui.key(key)
                time.sleep(.04)
            palette = capture("02-compose-picker")
            click(find(palette, "Compose", bounds=lambda x, y: 300 < x < 1000 and y > 80))
            wide = capture("03-wide")
            find(wide, "Navigator", bounds=lambda x, y: x < 300)
            find(wide, "Harbor.md", bounds=lambda x, y: 300 < x < 950)
            find(wide, "Companion", bounds=lambda x, y: x > 900)
            time.sleep(2)
            before = splits()
            (output / "layout-before.json").write_text(layout_path().read_text())

            resize(940)
            middle = capture("03b-intermediate")
            nav = find(middle, "Navigator", bounds=lambda x, y: x < 200 and y < 110)
            center = find(middle, "Harbor.md", bounds=lambda x, y: x > 180 and y < 180)
            tools = find(middle, "Companion", bounds=lambda x, y: x > 650 and y < 110)
            # Minimums are enforced on screen while the saved fractions stay unchanged.
            center_x, tools_x = int(center["left"]), int(tools["left"])
            from PIL import Image
            with Image.open(middle) as image:
                pixels = image.convert("RGB")
                border = pixels.getpixel((7, 450))
                edges = [x for x in range(pixels.width) if pixels.getpixel((x, 450)) == border]
            assert len(edges) == 6, edges
            widths = [edges[i + 1] - edges[i] for i in (0, 2, 4)]
            assert all(actual >= minimum for actual, minimum in zip(widths, (180, 440, 240))), widths
            find(middle, "quiet", bounds=lambda x, y: 180 < x < 700 and y > 180)
            time.sleep(2)
            assert splits() == before, (before, splits())

            resize(760)
            narrow = capture("04-compact")
            # The panes must remain directly accessible as temporary tabs.
            find(narrow, "Navigator", bounds=lambda x, y: y < 110)
            find(narrow, "Manuscript", bounds=lambda x, y: x < 85 and y < 110)
            # The first Manuscript is the editor; its body stays visible on shrink.
            find(narrow, "quiet", bounds=lambda x, y: x < 180 and 180 < y < 400)
            find(narrow, "Paragraph", bounds=lambda x, y: x < 100 and 110 < y < 180)
            click(find(narrow, "Companion", bounds=lambda x, y: y < 110))
            companion = capture("05-compact-companion")
            find(companion, "Companion", bounds=lambda x, y: y < 110)
            find(companion, "Prepare", bounds=lambda x, y: x < 100 and 180 < y < 260)
            click(find(companion, "Manuscript", bounds=lambda x, y: x < 85 and y < 110))
            editor = capture("06-compact-editor")
            find(editor, "Harbor.md", bounds=lambda x, y: y < 180)
            find(editor, "quiet", bounds=lambda x, y: x < 180 and 180 < y < 400)
            resize(1320)
            restored = capture("07-restored")
            find(restored, "Navigator", bounds=lambda x, y: x < 300)
            find(restored, "Harbor.md", bounds=lambda x, y: 300 < x < 950)
            find(restored, "Companion", bounds=lambda x, y: x > 900)
            time.sleep(2)
            after = splits()
            (output / "layout-after.json").write_text(layout_path().read_text())
            assert before == after, (before, after)
            assert prose.read_text() == original
            assert not (project / "novel.json").exists()
        (output / "observations.json").write_text(json.dumps({
            "binary": fingerprint(binary), "display": "private Xvfb",
            "wide_width": 1320, "intermediate_width": 940, "compact_width": 760,
            "intermediate_text_positions": {"editor": center_x, "companion": tools_x},
            "intermediate_pane_border_widths": widths,
            "split_fractions": before,
            "observed": ["Compose opens plain Harbor.md", "wide navigator/editor/companion",
                         "intermediate columns fit and saved ratios unchanged",
                         "compact editor content retained; Companion content then editor content visible", "wide layout restored",
                         "split fractions unchanged", "source unchanged; no novel.json"]
        }, indent=2) + "\n")
    print("PASS compact Compose layout")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("cli", type=Path)
    parser.add_argument("output", type=Path)
    args = parser.parse_args()
    check(args.binary.resolve(strict=True), args.cli.resolve(strict=True), args.output.resolve())
