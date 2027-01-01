#!/usr/bin/env python3
"""Review one Publisher suggestion using an isolated loopback provider."""
import argparse
import csv
import hashlib
import io
import json
import os
from pathlib import Path
import re
import runpy
import shutil
import subprocess as sp
import threading
import time

from qt_xvfb import X, XT

p = argparse.ArgumentParser(description=__doc__)
for name in ("binary", "output", "cli", "cut_fixture"):
    p.add_argument(name, type=Path)
a = p.parse_args()
out = a.output.resolve()
out.mkdir(parents=True, exist_ok=True)
editor = runpy.run_path(str(Path(__file__).with_name("measure-editor.py")))
scope = editor["desktop"].__wrapped__.__globals__
base = scope["fixture"]
posts = []
reply = ['{"line":"Suggested line","shot":"Suggested overlay"}']
release_reply = threading.Event()


def fixture(root, port, source):
    home = base(root, port, source)
    project = root / "project-first"
    shutil.copy2(Path("sdk/fixtures/publisher/title-cards.srt"), project / "cut.srt")
    shutil.copy2(a.cut_fixture / "title-cards.mp4", project / "cut.mp4")
    (project / "private-other.md").write_text("OTHER_SOURCE_SENTINEL\n")
    env = dict(HOME=str(root), QT_CODING_AGENT_DIR=str(home), PATH=os.environ["PATH"])

    def cli(*args):
        return sp.check_output([a.cli.resolve(), "workbench", *map(str, args)],
                               cwd=project, env=env, text=True).strip()

    pkg = root / "publisher.wspkg"
    pin = cli("pack", Path("examples/workbenches/publisher").resolve(), pkg)
    cli("install", pkg, pin)
    cli("enable", pin)
    cli("activate", pin, "publisher.ui")
    project_id, = (home / "workbenches/projects").glob("project-*.json")
    book = home / "workbenches/publisher/example.youtube.publisher" / (project_id.stem + ".authoring.json")
    book.parent.mkdir(parents=True, exist_ok=True)
    beats = []
    for i, (title, line) in enumerate((("Grid", "Start with a shared left edge."),
                                       ("PRIVATE_TYPE", "PRIVATE_TYPE_LINE"),
                                       ("PRIVATE_COLOUR", "PRIVATE_COLOUR_LINE"))):
        beats.append({"id": f"beat-{i}", "title": title, "line": line,
                      "source": "cut.srt" if i == 0 else "private-other.md",
                      "seconds": 12, "cue": i,
                      "shots": [{"id": f"shot-{i}", "role": "Title card", "status": "Planned"}]})
    sources = {name: hashlib.sha256((project / name).read_bytes()).hexdigest()
               for name in ("cut.srt", "private-other.md")}
    book.write_text(json.dumps({"version": 1, "script": {"brief": "three design tips", "beats": beats},
                                "history": [], "sources": sources}))
    return home


def respond(handler):
    if handler.path != "/v1/chat/completions":
        handler.send_error(404)
        return
    posts.append(json.loads(handler.rfile.read(int(handler.headers["Content-Length"]))))
    if len(posts) == 2:
        if not release_reply.wait(20):
            handler.send_error(504)
            return
    handler.send_response(200)
    handler.send_header("Content-Type", "text/event-stream")
    handler.end_headers()
    handler.wfile.write(("data: " + json.dumps({"choices": [{"delta": {"content": reply[0]}}]}) + "\n\n").encode())
    handler.wfile.write(b'data: {"choices":[{"delta":{},"finish_reason":"stop"}]}\n\ndata: [DONE]\n\n')


scope["fixture"] = fixture
editor["Stream"].do_POST = respond
with editor["desktop"](a.binary.resolve(), 60) as (ui, display, server, root):
    project = root / "project-first"
    book, = (root / "qt/workbenches/publisher/example.youtube.publisher").glob("*.authoring.json")
    original = json.loads(book.read_text())
    cut = project / "cut.srt"
    cut_bytes = cut.read_bytes()
    protected = {p: p.read_bytes() for p in project.iterdir() if p.is_file()}
    release = {p: p.read_bytes() for p in book.parent.glob("*.json") if p != book}

    def shot(name):
        time.sleep(.65)
        image = out / (name + ".png")
        sp.run(["import", "-display", display, "-window", hex(ui.win), image], check=True)
        return image

    def locate(label, image):
        crop = sp.check_output(["convert", image, "-crop", "390x880+930+0", "-resize", "200%", "png:-"])
        tsv = sp.check_output(["tesseract", "stdin", "stdout", "--psm", "11", "tsv"],
                              input=crop, stderr=sp.DEVNULL).decode()
        rows = [r for r in csv.DictReader(io.StringIO(tsv), delimiter="\t") if r["text"].strip()]
        norm = lambda s: "".join(c for c in s.lower() if c.isalnum())
        candidates = []
        for i in range(len(rows)):
            for n in range(1, min(8, len(rows)-i)+1):
                part = rows[i:i+n]
                if max(int(r["top"]) for r in part)-min(int(r["top"]) for r in part) > 35:
                    continue
                found = norm(" ".join(r["text"] for r in part))
                if found != norm(label):
                    continue
                x = min(int(r["left"]) for r in part)
                y = min(int(r["top"]) for r in part)
                right = max(int(r["left"])+int(r["width"]) for r in part)
                bottom = max(int(r["top"])+int(r["height"]) for r in part)
                candidates.append((n, (930+(x+right)//4, (y+bottom)//4)))
        return min(candidates)[1] if candidates else None

    def click(label, name=None, scroll=False):
        deadline = time.monotonic() + 25
        while time.monotonic() < deadline:
            image = shot(name or label.lower().replace(" ", "-"))
            pos = locate(label, image)
            if pos:
                ui.click(*pos)
                time.sleep(.4)
                return pos
            if scroll:
                XT.XTestFakeMotionEvent(ui.d, -1, 1220, 740, 0)
                for _ in range(3):
                    XT.XTestFakeButtonEvent(ui.d, 5, 1, 0)
                    XT.XTestFakeButtonEvent(ui.d, 5, 0, 0)
                    X.XFlush(ui.d)
                    time.sleep(.06)
        raise AssertionError(f"Missing {label!r}: {image}")

    def type_text(value):
        for c in value:
            key = {".": "period", " ": "space", "-": "minus"}.get(c, c.lower())
            ui.key(key, "Shift_L" if c.isupper() else None)
            time.sleep(.04)

    def click_below(label, value, replace=False):
        pos = click(label)
        ui.click(pos[0], pos[1]+30)
        if replace:
            ui.key("a", "Control_L")
        type_text(value)

    def text(image):
        return sp.check_output(["tesseract", image, "stdout", "--psm", "11"],
                               text=True, stderr=sp.DEVNULL).lower()

    def panel_text(image):
        crop = sp.check_output(["convert", image, "-crop", "390x880+930+0", "png:-"])
        return sp.check_output(["tesseract", "stdin", "stdout", "--psm", "11"],
                               input=crop, stderr=sp.DEVNULL).decode().lower()

    def scroll_top():
        XT.XTestFakeMotionEvent(ui.d, -1, 1220, 300, 0)
        for _ in range(16):
            XT.XTestFakeButtonEvent(ui.d, 4, 1, 0)
            XT.XTestFakeButtonEvent(ui.d, 4, 0, 0)
        X.XFlush(ui.d)
        time.sleep(.5)

    # Open Publisher through the host's panel menu.
    def full_click(label):
        image = shot("menu-" + label.replace(" ", "-"))
        tsv = sp.check_output(["tesseract", image, "stdout", "--psm", "11", "tsv"],
                              text=True, stderr=sp.DEVNULL)
        rows = [r for r in csv.DictReader(io.StringIO(tsv), delimiter="\t") if r["text"].strip()]
        norm = lambda s: "".join(c for c in s.lower() if c.isalnum())
        tokens = [norm(s) for s in label.split()]
        for i in range(len(rows)-len(tokens)+1):
            part = rows[i:i+len(tokens)]
            if [norm(r["text"]) for r in part] == tokens:
                r = part[0]
                ui.click(int(r["left"])+int(r["width"])//2, int(r["top"])+int(r["height"])//2)
                time.sleep(.5)
                return
        raise AssertionError(f"Missing {label}: {image}")

    full_click("Develop")
    full_click("Show panel")
    full_click("YouTube Publisher")
    click("Files")
    ui.click(1030, 266); type_text("cut.mp4")
    ui.click(1030, 314); type_text("cut.srt")
    click("Prepare locally")
    time.sleep(4)
    click("Script & shots")
    click("Suggest beats and shots", scroll=True)
    click_below("Source excerpt", "Start with a shared left edge.")
    click("Preview request")
    preview = shot("request-preview")
    assert not posts, "Preview sent a request"
    assert "three design tips" in text(preview)
    click("Send request")
    shot_label = click("Add planned shot")
    ui.click(shot_label[0], shot_label[1] + 30)
    ui.key("a", "Control_L")
    type_text("Author overlay")
    click("Apply selected")
    click("Save reviewed script")
    deadline = time.monotonic() + 20
    while time.monotonic() < deadline:
        saved = json.loads(book.read_text())
        if saved["version"] == 2:
            break
        time.sleep(.2)
    else:
        raise AssertionError("Script not saved")
    assert len(posts) == 1, posts
    payload = posts[0]
    messages = payload["messages"]
    assert len(messages) == 2, messages
    content = messages[1]["content"]
    if isinstance(content, list):
        content = "".join(part["text"] for part in content if part.get("type") == "text")
    request = json.loads(content)
    assert request == {"brief": "three design tips", "title": "Grid",
                       "line": "Start with a shared left edge.", "excerpt": "Start with a shared left edge."}, request
    assert "PRIVATE_" not in json.dumps(payload) and "cut.srt" not in json.dumps(payload)
    beats = saved["script"]["beats"]
    assert beats[0]["line"] == original["script"]["beats"][0]["line"]
    assert beats[0]["shots"][:-1] == original["script"]["beats"][0]["shots"]
    assert beats[0]["shots"][-1]["role"] == "Author overlay"
    assert beats[1:] == original["script"]["beats"][1:]
    assert saved["history"] == original["history"]
    previous = saved.get("previous_script")
    assert isinstance(previous, str) and re.fullmatch(r"[0-9a-f]{64}", previous), previous
    # Source drift after preview blocks a second send.
    click("Suggest beats and shots", scroll=True)
    click("Preview request")
    shot("second-preview")
    cut.write_bytes(cut_bytes + b"\n")
    click("Send request")
    deadline = time.monotonic() + 15
    while time.monotonic() < deadline:
        refused = shot("stale-refusal")
        if "script source changed" in text(refused):
            break
    else:
        raise AssertionError(f"Source drift not refused: {refused}")
    assert len(posts) == 1 and json.loads(book.read_text()) == saved
    cut.write_bytes(cut_bytes)
    # A reply arriving after source drift must also be discarded.
    click("Cancel suggestions")
    click("Suggest beats and shots", scroll=True)
    click("Preview request")
    click("Send request")
    deadline = time.monotonic() + 15
    while len(posts) < 2 and time.monotonic() < deadline:
        time.sleep(.1)
    assert len(posts) == 2, "Second loopback request did not arrive"
    cut.write_bytes(cut_bytes + b"\n")
    release_reply.set()
    deadline = time.monotonic() + 20
    while time.monotonic() < deadline:
        refused = shot("in-flight-stale-refusal")
        if "script source changed" in text(refused):
            break
    else:
        raise AssertionError(f"In-flight source drift not refused: {refused}")
    assert json.loads(book.read_text()) == saved
    cut.write_bytes(cut_bytes)
    # Accept only the edited line on a fresh request. Existing shots remain.
    click("Cancel suggestions")
    click("Suggest beats and shots", scroll=True)
    click("Preview request")
    click("Send request")
    line_label = click("Replace script line")
    ui.click(line_label[0], line_label[1] + 30)
    ui.key("a", "Control_L")
    type_text("Author line")
    click("Apply selected")
    click("Save reviewed script")
    deadline = time.monotonic() + 20
    while time.monotonic() < deadline:
        updated = json.loads(book.read_text())
        if updated["version"] == 3:
            break
        time.sleep(.2)
    else:
        raise AssertionError("Line-only script not saved")
    expected = json.loads(json.dumps(saved))
    expected["version"] = 3
    expected["script"]["beats"][0]["line"] = "Author line"
    next_previous = updated.get("previous_script")
    assert isinstance(next_previous, str) and re.fullmatch(r"[0-9a-f]{64}", next_previous), next_previous
    assert next_previous != previous, "Previous script revision did not change"
    expected["previous_script"] = next_previous
    assert updated == expected, updated
    assert len(posts) == 3
    # Reject an unexpected response shape without modifying the saved plan.
    reply[0] = '{"line":"Bad line","shot":"Bad shot","extra":true}'
    click("Suggest beats and shots", scroll=True)
    click("Preview request")
    click("Send request")
    deadline = time.monotonic() + 20
    while time.monotonic() < deadline:
        refused = shot("malformed-refusal")
        if "invalid suggestion" in text(refused):
            break
    else:
        raise AssertionError(f"Malformed reply not refused: {refused}")
    assert len(posts) == 4 and json.loads(book.read_text()) == updated
    # Browsing saved script snapshots must not change the current plan.
    current_bytes = book.read_bytes()
    click("Cancel suggestions")
    click("Previous scripts", scroll=True)
    def history_view(version):
        scroll_top()
        deadline = time.monotonic() + 20
        while time.monotonic() < deadline:
            image = shot(f"script-history-v{version}")
            words = panel_text(image)
            if re.search(rf"\bv{version}\b", words) and "read only" in words:
                return words
        raise AssertionError(f"Script history v{version} not visible: {image}")
    v2 = history_view(2)
    assert "start with a shared left edge" in v2 and "author overlay" in v2, v2
    assert "author line" not in v2, v2
    click("Earlier script")
    v1 = history_view(1)
    assert "start with a shared left edge" in v1 and "title card" in v1, v1
    assert "author overlay" not in v1 and "author line" not in v1, v1
    click("Back to script")
    scroll_top()
    current = shot("script-current-v3")
    assert "author line" in panel_text(current), current
    assert book.read_bytes() == current_bytes, "Browsing history changed the plan"
    assert len(posts) == 4
    assert all(p.read_bytes() == data for p, data in protected.items())
    assert {p: p.read_bytes() for p in book.parent.glob("*.json") if p != book} == release
    (out / "requests.json").write_text(json.dumps(posts, indent=2))
    print("PASS: scoped suggestions, selective edits, stale/malformed refusal and read-only script history")
