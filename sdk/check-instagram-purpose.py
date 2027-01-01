#!/usr/bin/env python3
"""Verify private Instagram card purposes in an isolated desktop and loopback fixture."""
import argparse
from contextlib import ExitStack
import csv
import hashlib
import io
import json
import os
from pathlib import Path
import re
import runpy
import shutil
import signal
import subprocess as sp
import threading
import time

from qt_xvfb import Desktop, X, XT, child, window

parser = argparse.ArgumentParser(description=__doc__)
for name in ("binary", "output", "cli", "images"):
    parser.add_argument(name, type=Path)
parser.add_argument("--guides", action="store_true", help="Also review and reuse a private series guide")
parser.add_argument("--campaigns", action="store_true", help="Also exercise independent local campaigns")
parser.add_argument("--layout", action="store_true", help="Verify crop-only guide reuse in a second campaign")
a = parser.parse_args()
out = a.output.resolve()
out.mkdir(parents=True, exist_ok=True)
editor = runpy.run_path(str(Path(__file__).with_name("measure-editor.py")))
scope = editor["desktop"].__wrapped__.__globals__
base = scope["fixture"]
posts = []
alts = ["blue square on gold and rose", "navy on orange and teal", "red square in a gold frame"]


def fixture(root, port, source):
    home = base(root, port, source)
    project = root / "project-first"
    for name in ("a.jpg", "b.jpg", "c.jpg"):
        shutil.copy2(a.images / name, project / name)
    env = dict(HOME=str(root), QT_CODING_AGENT_DIR=str(home), PATH=os.environ["PATH"])

    def cli(*args):
        return sp.check_output([a.cli.resolve(), "workbench", *map(str, args)],
                               cwd=project, env=env, text=True).strip()

    pkg = root / "instagram.wspkg"
    pin = cli("pack", Path("examples/workbenches/instagram").resolve(), pkg)
    cli("install", pkg, pin)
    cli("enable", pin)
    cli("activate", pin, "instagram.ui")
    project_id, = (home / "workbenches/projects").glob("project-*.json")
    record = home / "workbenches/instagram/example.instagram.author" / (project_id.stem + ".json")
    record.parent.mkdir(parents=True, exist_ok=True)
    record.write_text(json.dumps({
        "draft": {"brief": "contrast in three colours", "account": "studio",
                  "caption": "colour in three frames", "disclosure": "none",
                  "cards": [{"source": f, "alt": alt,
                             "x": 125 if a.layout and i == 0 else 500,
                             "y": 840 if a.layout and i == 0 else 500}
                            for i, (f, alt) in enumerate(zip(("a.jpg", "b.jpg", "c.jpg"), alts))]},
        "version": 1, "reviewed": None,
    }))
    return home


def respond(handler):
    if handler.path != "/v1/chat/completions":
        handler.send_error(404)
        return
    posts.append(json.loads(handler.rfile.read(int(handler.headers["Content-Length"]))))
    reply = json.dumps({"captions": ["New caption one", "New caption two"],
                        "cards": [{"number": 1, "purpose": "Model purpose", "alt": "Model alt"}]})
    handler.send_response(200)
    handler.send_header("Content-Type", "text/event-stream")
    handler.end_headers()
    handler.wfile.write(("data: " + json.dumps({"choices": [{"delta": {"content": reply}}]}) +
                         '\n\ndata: {"choices":[{"delta":{},"finish_reason":"stop"}]}\n\ndata: [DONE]\n\n').encode())


scope["fixture"] = fixture
editor["Stream"].do_POST = respond
with editor["desktop"](a.binary.resolve(), 60) as (ui, display, server, root), ExitStack() as processes:
    project = root / "project-first"
    record, = (root / "qt/workbenches/instagram/example.instagram.author").glob("project-*.json")
    originals = {p: p.read_bytes() for p in project.glob("*.jpg")}

    def shot(name):
        time.sleep(.65)
        image = out / (name + ".png")
        sp.run(["import", "-display", display, "-window", hex(ui.win), image], check=True)
        return image

    def rows(image):
        raw = sp.check_output(["tesseract", image, "stdout", "--psm", "11", "tsv"],
                              stderr=sp.DEVNULL).decode()
        return [r for r in csv.DictReader(io.StringIO(raw), delimiter="\t") if r["text"].strip()]

    norm = lambda s: "".join(c for c in s.lower() if c.isalnum())

    def locate(label, image, panel=True):
        words = rows(image)
        candidates = []
        for i in range(len(words)):
            for n in range(1, min(8, len(words)-i)+1):
                part = words[i:i+n]
                if panel and min(int(r["left"]) for r in part) < 930:
                    continue
                if max(int(r["top"]) for r in part)-min(int(r["top"]) for r in part) > 24:
                    continue
                if norm(" ".join(r["text"] for r in part)) == norm(label):
                    x = (min(int(r["left"]) for r in part) +
                         max(int(r["left"])+int(r["width"]) for r in part))//2
                    y = (min(int(r["top"]) for r in part) +
                         max(int(r["top"])+int(r["height"]) for r in part))//2
                    candidates.append((n, x, y))
        return min(candidates)[1:] if candidates else None

    def wheel(direction):
        XT.XTestFakeMotionEvent(ui.d, -1, 1220, 720, 0)
        for _ in range(4):
            XT.XTestFakeButtonEvent(ui.d, 5 if direction == "down" else 4, 1, 0)
            XT.XTestFakeButtonEvent(ui.d, 5 if direction == "down" else 4, 0, 0)
            X.XFlush(ui.d)
            time.sleep(.04)

    def click(label, panel=True, scroll=True):
        deadline = time.monotonic()+25
        while time.monotonic() < deadline:
            image = shot(label.replace(" ", "-"))
            pos = locate(label, image, panel)
            if pos:
                ui.click(*pos)
                time.sleep(.5)
                return pos
            if scroll:
                wheel("down")
        raise AssertionError(f"Missing {label!r}: {image}")

    def enter_below(label, value):
        deadline = time.monotonic() + 20
        pos = None
        while time.monotonic() < deadline:
            image = shot("field-" + label.replace(" ", "-"))
            pos = locate(label, image)
            if pos:
                break
            wheel("down")
        assert pos, f"Missing {label}: {image}"
        ui.click(pos[0], pos[1]+28)
        ui.key("a", "Control_L")
        for c in value:
            ui.key({" ": "space", "-": "minus", ".": "period"}.get(c, c.lower()), "Shift_L" if c.isupper() else None)
            time.sleep(.035)

    def wait_version(version):
        deadline = time.monotonic()+20
        while time.monotonic() < deadline:
            data = json.loads(record.read_text())
            if data["version"] == version:
                return data
            time.sleep(.2)
        raise AssertionError(f"Version {version} not saved: {data}")

    click("Develop", panel=False, scroll=False)
    click("Show panel", panel=False, scroll=False)
    click("Instagram Author", panel=False, scroll=False)
    guide_markers = ("Private voice marker", "Private visual marker", "Private guide purpose")
    if a.layout:
        main_bytes = record.read_bytes()
        click("Guides")
        click("New guide")
        enter_below("Guide name", "Studio guide")
        click("Include current crops")
        click("Save guide")
        click("Back to carousel") if locate("Back to carousel", shot("guide-list")) else None
        click("Campaigns")
        image = shot("layout-campaign-name")
        pos = locate("Campaign name", image)
        assert pos, image
        ui.click(*pos)
        for c in "Type study":
            ui.key("space" if c == " " else c.lower(), "Shift_L" if c.isupper() else None)
            time.sleep(.035)
        click("Create campaign")
        time.sleep(2)
        enter_below("Brief", "Type in three frames")
        enter_below("Destination", "studio")
        click("Save draft")
        deadline = time.monotonic() + 20
        campaign_files = []
        while time.monotonic() < deadline:
            campaign_files = list(record.with_suffix(".campaigns").glob("*.json"))
            if campaign_files and json.loads(campaign_files[0].read_text())["version"] > 0:
                break
            time.sleep(.2)
        assert len(campaign_files) == 1
        before = json.loads(campaign_files[0].read_text())["draft"]
        click("Guides")
        click("Preview Studio guide")
        click("Apply crop layout")
        time.sleep(2)
        click("Save draft")
        deadline = time.monotonic() + 20
        after = before
        while time.monotonic() < deadline:
            after = json.loads(campaign_files[0].read_text())["draft"]
            if after["cards"][0]["x"] == 125:
                break
            time.sleep(.2)
        expected_layout = json.loads(json.dumps(before))
        for card, (x, y) in zip(expected_layout["cards"], ((125, 840), (500, 500), (500, 500))):
            card.update(x=x, y=y)
        assert after == expected_layout, after
        assert after["brief"] == "Type in three frames"
        assert record.read_bytes() == main_bytes
        assert not posts
        print("PASS: crop layout reused without changing other fields or Main")
        raise SystemExit(0)
    if a.guides or a.campaigns:
        click("Guides")
        click("New guide")
        enter_below("Guide name", "Studio guide")
        enter_below("Brief template", "alternate brief template")
        enter_below("Voice", guide_markers[0])
        enter_below("Visual direction", guide_markers[1])
        enter_below("Card 2 purpose", guide_markers[2])
        click("Save guide")
        click("Preview Studio guide")
        click("Fill blank fields")
        click("Save draft")
        filled = wait_version(2)
        assert filled["draft"]["brief"] == "contrast in three colours", filled
        assert filled["draft"]["cards"][1]["purpose"] == guide_markers[2], filled
        # Restart the isolated process against the same private project and home.
        d = ui.d
        os.kill(server.app_pid, signal.SIGTERM)
        time.sleep(2)
        env = dict(HOME=str(root), PATH=os.environ["PATH"], DISPLAY=display,
                   QT_CODING_AGENT_DIR=str(root / "qt"), XDG_RUNTIME_DIR=str(root),
                   WGPU_BACKEND="vulkan")
        app = processes.enter_context(child(
            [a.binary.resolve(), "--cwd", project, "--no-extensions"], env=env, cwd=root,
            stderr=sp.DEVNULL))
        ui = Desktop(d, window(display, app))
        time.sleep(2)
        if not locate("Guides", shot("restarted-carousel")):
            click("Show panel", panel=False, scroll=False)
            click("Instagram Author", panel=False, scroll=False)
        click("Guides")
        click("Preview Studio guide")
        click("All guides")
        click("Back to carousel")
    if a.campaigns:
        # Creating and switching campaigns must preserve each unsaved form.
        for _ in range(8):
            wheel("up")
        enter_below("Caption", "Unsaved main caption")
        click("Campaigns")
        image = shot("campaign-name")
        pos = locate("Campaign name", image)
        assert pos, image
        ui.click(*pos)
        for c in "Type study":
            ui.key("space" if c == " " else c.lower(), "Shift_L" if c.isupper() else None)
            time.sleep(.035)
        click("Create campaign")
        time.sleep(2)  # Creation selects the new campaign.
        enter_below("Brief", "Type in three frames")
        enter_below("Destination", "studio")
        click("Campaigns")
        click("Main carousel")
        assert locate("Unsaved main caption", shot("main-unsaved-return"))
        click("Save draft")
        click("Campaigns")
        click("Type study")
        assert locate("Type in three frames", shot("named-unsaved-return"))
        click("Guides")
        click("Preview Studio guide")
        click("All guides")
        click("Back to carousel")
        click("Save draft")
        deadline = time.monotonic() + 20
        campaign_files = []
        while time.monotonic() < deadline:
            campaign_files = list(record.with_suffix(".campaigns").glob("*.json"))
            if campaign_files and json.loads(campaign_files[0].read_text())["version"] > 0:
                break
            time.sleep(.2)
        assert len(campaign_files) == 1, campaign_files
        named = json.loads(campaign_files[0].read_text())
        assert named["draft"]["brief"] == "Type in three frames"
        assert json.loads(record.read_text())["draft"]["caption"] == "Unsaved main caption"
        assert not posts
        os.kill(app.pid, signal.SIGTERM)
        time.sleep(2)
        app = processes.enter_context(child(
            [a.binary.resolve(), "--cwd", project, "--no-extensions"], env=env, cwd=root,
            stderr=sp.DEVNULL))
        ui = Desktop(d, window(display, app))
        time.sleep(2)
        if not locate("Campaigns", shot("campaigns-restarted")):
            click("Show panel", panel=False, scroll=False)
            click("Instagram Author", panel=False, scroll=False)
        click("Campaigns")
        click("Type study")
        assert locate("Type in three frames", shot("named-restored"))
        click("Guides")
        click("Preview Studio guide")
        click("All guides")
        click("Back to carousel")
        click("Campaigns")
        click("Main carousel")
        assert locate("Unsaved main caption", shot("main-restored"))
        assert not posts
        print("PASS: independent campaigns retain drafts and shared private guide across restart")
        raise SystemExit(0)
    enter_below("Card purpose", "Private opening")
    click("Save draft")
    manual = wait_version(3 if a.guides else 2)
    assert manual["draft"]["cards"][0]["purpose"] == "Private opening"
    click("Suggest carousel copy")
    # The checkbox label includes the description. Click its box by its unique first words.
    image = shot("copy-selection")
    words = [r for r in rows(image) if r["text"].lower() == "blue" and int(r["top"]) > 500
             and int(r["left"]) > 930]
    assert len(words) == 1, image
    word = words[0]
    ui.click(967, int(word["top"]) + int(word["height"]) // 2)
    click("Preview copy request")
    assert not posts
    click("Send copy request")
    click("Replace purpose")
    # Purpose input is the line immediately below the checkbox.
    image = shot("purpose-selected")
    pos = locate("Replace purpose", image)
    assert pos, image
    ui.click(pos[0], pos[1]+28)
    ui.key("a", "Control_L")
    for c in "Author opening":
        ui.key("space" if c == " " else c.lower(), "Shift_L" if c.isupper() else None)
        time.sleep(.035)
    click("Apply selected copy to draft")
    # Reorder the card with its private purpose.
    for _ in range(8):
        wheel("up")
    click("Move later")
    click("Save draft")
    saved = wait_version(4 if a.guides else 3)
    expected = json.loads(json.dumps(manual["draft"]))
    expected["cards"][0]["purpose"] = "Author opening"
    expected["cards"][0], expected["cards"][1] = expected["cards"][1], expected["cards"][0]
    assert saved["draft"] == expected, saved
    assert len(posts) == 1, posts
    payload = posts[0]
    assert "tools" not in payload and len(payload["messages"]) == 2
    content = payload["messages"][1]["content"]
    if isinstance(content, list):
        content = "".join(part["text"] for part in content if part.get("type") == "text")
    assert json.loads(content) == {"brief": "contrast in three colours",
                                   "cards": [{"number": 1, "description": alts[0]}]}, content
    assert "Private opening" not in json.dumps(payload) and "Author opening" not in json.dumps(payload)
    if a.guides:
        assert all(marker not in json.dumps(payload) for marker in guide_markers)
    # Reload persisted private data, then review and export only public fields.
    for _ in range(8):
        wheel("up")
    click("Reload")
    click("Discard edits and reload")
    # The card tab is above the copy-request checkboxes with similar labels.
    time.sleep(1)
    ui.click(1032, 354)
    image = shot("reloaded-purpose")
    crop = sp.check_output(["convert", image, "-crop", "390x880+930+0", "-resize", "200%", "png:-"])
    visible = sp.check_output(["tesseract", "stdin", "stdout", "--psm", "6"],
                              input=crop, stderr=sp.DEVNULL).decode().lower()
    assert "author opening" in visible and "blue square" in visible, image
    click("Preview all three")
    click("Review carousel")
    click("Export carousel")
    deadline = time.monotonic()+20
    while not list(project.glob("carousel-*")) and time.monotonic()<deadline:
        time.sleep(.2)
    export, = project.glob("carousel-*")
    assert (export/"caption.txt").read_text() == expected["caption"]
    assert json.loads((export/"alt.json").read_text()) == [c["alt"] for c in expected["cards"]]
    public = (export/"caption.txt").read_bytes() + (export/"alt.json").read_bytes() + (export/"release.json").read_bytes()
    assert b"Author opening" not in public and b"Private opening" not in public
    if a.guides:
        assert all(marker.encode() not in public for marker in guide_markers)
    assert all(p.read_bytes() == b for p, b in originals.items())
    assert len(posts) == 1
    (out/"requests.json").write_text(json.dumps(posts, indent=2))
    print("PASS: private purpose edited, independently applied, reordered, reloaded and excluded from public export")
