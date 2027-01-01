#!/usr/bin/env python3
"""Check package graph destinations on a private Linux Xvfb display."""
import argparse
import csv
import io
import json
import os
from pathlib import Path
import subprocess as sp
import sys
import tempfile
import time

from qt_xvfb import Desktop, X, XT, child, fingerprint, private_display, window


def check(binary, cli, output):
    output.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="qt-activity-") as tmp, private_display(60) as (display, d):
        root = Path(tmp)
        home, project, package = (root / name for name in ("agent", "project-first", "package"))
        for folder in (home, project, package):
            folder.mkdir()
        source = project / "fixture.rs"
        source.write_text("fn fixture() { }\n")
        (project / "Cargo.toml").write_text('[package]\nname = "fixture"\nversion = "0.1.0"\nedition = "2021"\n')
        (project / "src").mkdir()
        (project / "src/lib.rs").write_text("pub fn fixture_call() { helper(); }\nfn helper() {}\n")
        original = Path("examples/workbenches/development")
        manifest = (original / "plugin.toml").read_text().replace("example.development.workbench", "fixture.activity.workbench")
        script = (original / "init.rhai").read_text().replace("example.development.workbench", "fixture.activity.workbench")
        script = script.replace('kind: "software"', 'kind: "custom"')
        script = (script.replace('"Software"', '"Fixture activity"')
                  .replace('"Code relationships"', '"Fixture relationships"')
                  .replace('overview: "Diff and tests"', 'overview: "Fixture overview"')
                  .replace('navigator: ["Files", "Symbols"]', 'navigator: ["Fixture navigator"]')
                  .replace('context: ["File", "Selection", "Diagnostics"]', 'context: ["Fixture context"]')
                  .replace('surface: "Editor",', '''surface: "Editor",
            navigator_view: "fixture.activity.workbench.calls",
            inspector_view: "fixture.activity.workbench.calls",
            overview_view: "fixture.activity.workbench.calls",'''))
        (package / "plugin.toml").write_text(manifest)
        (package / "init.rhai").write_text(script)
        env = dict(HOME=tmp, PATH=os.environ["PATH"], DISPLAY=display,
                   QT_CODING_AGENT_DIR=str(home), XDG_RUNTIME_DIR=tmp, WGPU_BACKEND="vulkan")

        def workbench(*args):
            return sp.check_output([cli, "workbench", *args], cwd=project, env=env, text=True).strip()

        artifact = root / "fixture.wspkg"
        pin = workbench("pack", package, artifact)
        workbench("install", artifact, pin)
        workbench("enable", pin)
        workbench("activate", pin, "graph.calls.read", "layout.compose")
        log = output / "app.log"
        with log.open("w") as stderr, child(
            [binary, "--cwd", project, "--no-extensions"], cwd=project, env=env, stderr=stderr
        ) as app:
            win = window(display, app)
            ui = Desktop(d, win)
            time.sleep(2)

            def capture(name):
                time.sleep(0.8)
                path = output / f"{name}.png"
                sp.run(["import", "-display", display, "-window", hex(win), path], check=True)
                return path

            def words(path, crop=None):
                args = ["tesseract", str(path), "stdout", "--psm", "11", "tsv"]
                if crop:
                    image = sp.check_output(["convert", path, "-crop", crop, "+repage", "png:-"])
                    args[1] = "stdin"
                    data = sp.check_output(args, input=image, stderr=sp.DEVNULL).decode()
                else:
                    data = sp.check_output(args, stderr=sp.DEVNULL, text=True)
                return list(csv.DictReader(io.StringIO(data), delimiter="\t"))

            def locate(path, phrase, region=None):
                # Group OCR words by their line so repeated graph titles can be scoped to a pane.
                crop = f"{region[2]}x{region[3]}+{region[0]}+{region[1]}" if region else None
                rows = words(path, crop)
                groups = {}
                for row in rows:
                    if row["text"].strip():
                        key = tuple(row[k] for k in ("block_num", "par_num", "line_num"))
                        groups.setdefault(key, []).append(row)
                target = phrase.lower().split()
                for line in groups.values():
                    for i in range(len(line) - len(target) + 1):
                        match = line[i:i + len(target)]
                        if [r["text"].lower().strip(".,:") for r in match] == target:
                            row = match[0]
                            x = int(row["left"]) + int(row["width"]) // 2
                            y = int(row["top"]) + int(row["height"]) // 2
                            return x + (region[0] if region else 0), y + (region[1] if region else 0)
                raise AssertionError(f"Missing {phrase!r} in {path} region {region}")

            def click_text(path, phrase, region=None):
                ui.click(*locate(path, phrase, region))
                time.sleep(0.5)

            def assert_graph(name):
                path = capture(name)
                text = sp.check_output(["tesseract", path, "stdout", "--psm", "11"],
                                       stderr=sp.DEVNULL, text=True).lower()
                if not any(t in text for t in ("auto-arrange", "no indexed functions yet")):
                    raise AssertionError(f"Graph controls missing in {path}: {text[:500]}")
                return path

            def editor_usable(name):
                def control(key):
                    code = X.XKeysymToKeycode(d, X.XStringToKeysym(b"Control_L"))
                    XT.XTestFakeKeyEvent(d, code, 1, 0)
                    X.XFlush(d)
                    time.sleep(0.12)
                    ui.key(key)
                    time.sleep(0.23)
                    XT.XTestFakeKeyEvent(d, code, 0, 0)
                    X.XFlush(d)
                ui.key("2", "Control_L")
                time.sleep(0.8)
                path = capture(name)
                click_text(path, "fixture.rs", (0, 0, 270, 850))
                time.sleep(0.7)
                path = capture(name + "-opened")
                # Direct editor typing and undo must remain available after every jump.
                ui.click(500, 229)
                control("Home")
                ui.key("x")
                time.sleep(0.3)
                def copy_buffer():
                    with child([sys.executable, "-c",
                        "import tkinter as t; r=t.Tk(); r.withdraw(); r.clipboard_clear(); r.clipboard_append('sentinel'); r.update(); r.mainloop()"],
                        env=env):
                        time.sleep(0.4)
                        control("a")
                        control("c")
                        time.sleep(0.4)
                        return sp.check_output([sys.executable, "-c",
                            "import tkinter as t,sys; r=t.Tk(); r.withdraw(); sys.stdout.write(r.clipboard_get()); r.destroy()"],
                            env=env, timeout=3)
                typed = copy_buffer()
                assert typed == b"xfn fixture() { }\n", f"Editor did not accept typing: {typed!r}"
                control("z")
                time.sleep(0.3)
                undone = copy_buffer()
                assert undone == b"fn fixture() { }\n", f"Undo did not restore editor buffer: {undone!r}"
                capture(name + "-undo")

            initial = capture("initial")
            click_text(initial, "Fixture relationships", (0, 0, 270, 850))
            assert_graph("navigator-graph")
            editor_usable("navigator-editor")

            current = capture("context")
            click_text(current, "Context", (930, 0, 390, 850))
            context = capture("context-ready")
            click_text(context, "Fixture relationships", (930, 0, 390, 850))
            assert_graph("inspector-graph")
            editor_usable("inspector-editor")

            # Project menu provides the overview independently of the workspace docks.
            ui.click(160, 22)
            menu = capture("project-menu")
            click_text(menu, "Overview")
            overview = capture("overview")
            click_text(overview, "Fixture relationships", (0, 45, 660, 80))
            assert_graph("overview-graph")
            editor_usable("overview-editor")
            assert source.read_text() == "fn fixture() { }\n", "Unexpected disk write"
            (output / "observations.json").write_text(json.dumps(
                dict(binary=fingerprint(binary), package=pin, display="private Xvfb",
                     destinations=["Navigator", "Companion Context", "Overview"],
                     editor="focused and typed then undo after each destination; disk unchanged"), indent=2) + "\n")
    print(f"Activity destinations passed; evidence in {output}")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("cli", type=Path)
    parser.add_argument("output", type=Path)
    args = parser.parse_args()
    check(args.binary.resolve(strict=True), args.cli.resolve(strict=True), args.output.resolve())
