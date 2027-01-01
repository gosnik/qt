#!/usr/bin/env python3
"""Exercise existing-file manuscript organization on a private Xvfb desktop."""
import argparse
import json
import os
from pathlib import Path
import runpy
import shutil
import subprocess as sp
import time

from qt_novelist import install
from qt_xvfb import Desktop, X, XT, child, window

p = argparse.ArgumentParser(description=__doc__)
p.add_argument("binary", type=Path)
p.add_argument("output", type=Path)
p.add_argument("cli", type=Path)
p.add_argument("--calibrate", action="store_true")
args = p.parse_args()
args.output.mkdir(parents=True, exist_ok=True)
editor = runpy.run_path(str(Path(__file__).with_name("measure-editor.py")))
install(editor, args.cli)
scope = editor["desktop"].__wrapped__.__globals__
fixture = scope["fixture"]
sources = {"harbour": "# Harbour\n\nThe amber light.\n",
           "fog": "# Fog\n\nThe silver mist.\n",
           "tide": "# Tide\n\nThe blue water.\n"}


def prepare(root, port, source):
    home = fixture(root, port, source)
    project = root / "project-first"
    (project / "article.md").unlink()
    folder = project / "drafts"
    folder.mkdir()
    for name, text in sources.items():
        (folder / (name + ".md")).write_text(text)
    return home


scope["fixture"] = prepare
with editor["desktop"](args.binary.resolve(), 60) as (ui, display, server, root):
    project = root / "project-first"

    def shot(name):
        time.sleep(.8)
        sp.run(["import", "-display", display, "-window", hex(ui.win),
                args.output / (name + ".png")], check=True)

    def click(x, y):
        ui.click(x, y)
        time.sleep(.45)

    def right(x, y):
        XT.XTestFakeMotionEvent(ui.d, -1, x, y, 0)
        X.XFlush(ui.d)
        time.sleep(.15)
        for down in (1, 0):
            XT.XTestFakeButtonEvent(ui.d, 3, down, 0)
            X.XFlush(ui.d)
            time.sleep(.08)
        time.sleep(.4)

    editor["palette"](ui, "harbour")
    editor["palette"](ui, "compose")
    shot("compose")
    # Explorer Files tree and per-file context menu.
    click(193, 196)
    shot("files")
    click(30, 299)
    shot("expanded")
    right(110, 360)
    shot("menu")
    click(170, 375)
    shot("first-added")
    right(90, 354)
    click(155, 369)
    time.sleep(1)
    right(90, 418)
    click(155, 433)
    time.sleep(1)
    click(38, 196)  # Story
    shot("story")
    click(115, 389)  # Fog
    ui.key("Up", "Alt_L")
    time.sleep(1)
    shot("scene-moved")
    click(90, 354)  # Rename the unassigned chapter
    shot("rename")
    def enter(text):
        for letter in text:
            ui.key(letter)
            time.sleep(.06)

    click(100, 383)
    enter("coast")
    click(90, 410)
    time.sleep(1)
    shot("chapter")
    click(130, 296)  # Move selected scene to chapter
    shot("move-menu")
    click(100, 325)
    enter("offshore")
    click(75, 351)
    time.sleep(1)
    shot("split-chapters")
    click(85, 542)  # Move offshore chapter
    shot("chapter-menu")
    click(85, 567)  # Move up
    time.sleep(1)
    shot("chapter-reordered")
    click(120, 607)  # Tide, within coast
    ui.key("Up", "Alt_L")
    time.sleep(1)
    shot("scene-reordered")
    click(1210, 66)  # Manuscript tools
    shot("tools")
    click(1070, 671)  # Publish
    shot("publish")
    if args.calibrate:
        raise SystemExit(0)
    def manifest():
        return json.loads((project / "novel.json").read_text())["scenes"]

    scenes = manifest()
    assert [s["file"] for s in scenes] == ["drafts/fog.md", "drafts/tide.md", "drafts/harbour.md"], scenes
    assert [s["chapter"] for s in scenes] == ["offshore", "coast", "coast"], scenes
    for name, text in sources.items():
        assert (project / "drafts" / (name + ".md")).read_text() == text
    # Close and reopen the selected scene through its Explorer row.
    click(370, 106)
    click(120, 575)
    shot("reopened")
    published = project / "published"
    click(1065, 700)  # MD
    deadline = time.monotonic() + 10
    while not list(published.glob("*.md")) and time.monotonic() < deadline:
        time.sleep(.1)
    output, = published.glob("*.md")
    result = output.read_text()
    assert result.index("The silver mist.") < result.index("The blue water.") < result.index("The amber light.")
    shutil.copy2(output, args.output / output.name)
    # Terminate only the app launched by this private desktop, then start a
    # fresh process against the same project and private home.
    os.kill(server.app_pid, 15)
    time.sleep(1)
    env = dict(HOME=str(root), PATH=os.environ["PATH"], DISPLAY=display,
               QT_EDITOR_TIMINGS="1", QT_CODING_AGENT_DIR=str(root / "qt"),
               XDG_RUNTIME_DIR=str(root), WGPU_BACKEND="vulkan")
    with (args.output / "restart.log").open("wb") as log, child(
        [args.binary.resolve(), "--cwd", project, "--no-extensions"], env=env, cwd=root, stderr=log
    ) as app:
        ui = Desktop(ui.d, window(display, app))
        time.sleep(1)
        editor["palette"](ui, "compose")
        click(38, 196)  # Story
        shot("restart-story")
        nav = sp.check_output(["convert", args.output / "restart-story.png",
                               "-crop", "250x800+0+70", "png:-"])
        words = sp.check_output(["tesseract", "stdin", "stdout", "--psm", "11"],
                                input=nav, stderr=sp.DEVNULL).decode().lower()
        assert words.index("fog") < words.index("tide") < words.index("harbour"), words
        editor["palette"](ui, "tide")
        shot("restart-open")
        words = sp.check_output(["tesseract", args.output / "restart-open.png", "stdout",
                                 "--psm", "11"], text=True, stderr=sp.DEVNULL).lower()
        assert "the blue water" in words, words
        assert manifest() == scenes
        for name, text in sources.items():
            assert (project / "drafts" / (name + ".md")).read_bytes() == text.encode()
    assert not server.streams
    print("PASS existing nested paths, scene/chapter order, export and process restart")
