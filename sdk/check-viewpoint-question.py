#!/usr/bin/env python3
"""Verify a private, isolated reader-viewpoint question on a loopback model."""
import argparse
import csv
import io
import json
import os
from pathlib import Path
import runpy
import shutil
import subprocess as sp
import time

from qt_novelist import install
from qt_xvfb import X, XT

p = argparse.ArgumentParser(description=__doc__)
p.add_argument("binary", type=Path)
p.add_argument("output", type=Path)
p.add_argument("cli", type=Path)
p.add_argument("book", type=Path)
p.add_argument("--finding", choices=("approve", "stale", "fact", "relationship"), help="Exercise route finding decisions")
p.add_argument("--discovery", action="store_true", help="Exercise author discovery before the reader question")
args = p.parse_args()
args.output.mkdir(parents=True, exist_ok=True)
editor = runpy.run_path(str(Path(__file__).with_name("measure-editor.py")))
install(editor, args.cli)
scope = editor["desktop"].__wrapped__.__globals__
fixture = scope["fixture"]
assert not any(path.is_symlink() for path in args.book.rglob("*"))
original = {p.relative_to(args.book): p.read_bytes() for p in args.book.rglob("*") if p.is_file()}
posts = []
first_scene = None


def prepare(root, port, source):
    global first_scene
    home = fixture(root, port, source)
    project = root / "project-first"
    (project / "article.md").unlink()
    shutil.copytree(args.book, project, dirs_exist_ok=True)
    # Only the first scene is visited on opening the reader.
    book = json.loads((project / "novel.json").read_text())
    scenes = book["scenes"]
    first, other = scenes[0]["id"], scenes[1]["id"]
    first_scene = first
    notes = {"entities": [
        {"id": "kit", "name": "Kit", "kind": "character", "sources": [{"scene": first}]},
        {"id": "jo", "name": "Jo", "kind": "character", "sources": [{"scene": first}]},
    ], "notes": [
        {"kind": "fact", "subject": "Tide", "attribute": "level", "claim": "rising",
         "state": "approved", "sources": [{"scene": first}], "reader_at": [first]},
        {"kind": "fact", "claim": "UNVISITED_SENTINEL", "state": "approved",
         "sources": [{"scene": other}], "reader_at": [other]},
    ]}
    if args.discovery:
        # Match the fork and merge in viewpoints_and_comparisons_use_reachable_discoveries_only.
        import copy
        for sid in ("scene-003", "scene-004"):
            scene = copy.deepcopy(scenes[1])
            scene.update(id=sid, title=sid)
            scenes.append(scene)
            (project / "manuscript" / (sid + ".md")).write_text("A new arrival.\n")
        (project / "novel.json").write_text(json.dumps(book))
        left, right, end = other, "scene-003", "scene-004"
        graph = {"schema": 1, "entry": first, "choices": {
            first: [{"label": "Gate", "to": left}, {"label": "Dock", "to": right}],
            left: [{"label": "Home", "to": end}], right: [{"label": "Home", "to": end}],
        }}
        (project / "story/structure.json").write_text(json.dumps(graph))
        notes = {"entities": [{"id": "ada", "name": "Ada", "kind": "character", "sources": [{"scene": left}]}],
                 "notes": [
            {"kind": "secret", "claim": "spare oar", "state": "approved", "sources": [{"scene": first}], "known_by": [{"character_id": "ada", "scene": first}]},
            {"kind": "fact", "subject": "Tide", "attribute": "level", "claim": "rising", "state": "approved", "sources": [{"scene": first}], "reader_at": [first]},
            {"kind": "belief", "subject": "Tide", "attribute": "level", "claim": "falling", "state": "approved", "sources": [{"scene": first}], "known_by": [{"character": "Mara", "scene": first}]},
            {"kind": "secret", "claim": "brass key", "state": "approved", "sources": [{"scene": left}], "known_by": [{"character": "Mara", "scene": end}], "reader_at": [left]},
            {"kind": "fact", "claim": "impossible", "state": "approved", "sources": [{"scene": left}], "reader_at": [right]},
            {"kind": "fact", "claim": "discarded", "state": "rejected", "sources": [{"scene": first}], "reader_at": [first]},
        ]}
    (project / "story").mkdir(exist_ok=True)
    (project / "story/notes.json").write_text(json.dumps(notes))
    return home


def respond(handler):
    if handler.path != "/v1/chat/completions":
        handler.send_error(404)
        return
    posts.append(json.loads(handler.rfile.read(int(handler.headers["Content-Length"]))))
    handler.send_response(200)
    handler.send_header("Content-Type", "text/event-stream")
    handler.end_headers()
    answer = "The tide is rising."
    if args.finding:
        answer = json.dumps({"findings": [
            {"visit": 1, "scene": first_scene, "quote": "An existing scene",
             "advice": "Consider a stronger opening.", "replacement": "A distant scene"},
            {"visit": 1, "scene": first_scene, "quote": "Return",
             "advice": "Clarify the destination.", "replacement": "Homecoming"},
        ]})
    handler.wfile.write(("data: " + json.dumps({"choices": [{"delta": {"content": answer}}]}) + "\n\n").encode())
    handler.wfile.write(b'data: {"choices":[{"delta":{},"finish_reason":"stop"}]}\n\ndata: [DONE]\n\n')


scope["fixture"] = prepare
editor["Stream"].do_POST = respond
with editor["desktop"](args.binary.resolve(), 60) as (ui, display, server, root):
    def shot(name):
        time.sleep(.7)
        path = args.output / (name + ".png")
        sp.run(["import", "-display", display, "-window", hex(ui.win), path], check=True)
        return path

    def find(label, right=True, scroll=True):
        for attempt in range(7 if scroll else 1):
            found = locate(label, right)
            if found:
                return found
            XT.XTestFakeMotionEvent(ui.d, -1, 1200, 740, 0)
            for _ in range(4):
                XT.XTestFakeButtonEvent(ui.d, 5, 1, 0)
                XT.XTestFakeButtonEvent(ui.d, 5, 0, 0)
                X.XFlush(ui.d)
                time.sleep(.08)
        raise AssertionError(f"Missing {label}")

    def locate(label, right):
        path = shot("search")
        data = sp.check_output(["tesseract", path, "stdout", "--psm", "11", "tsv"],
                               text=True, stderr=sp.DEVNULL)
        lines = {}
        for row in csv.DictReader(io.StringIO(data), delimiter="\t"):
            if row["text"].strip():
                key = tuple(row[k] for k in ("block_num", "par_num", "line_num"))
                lines.setdefault(key, []).append(row)
        for words in lines.values():
            for i in range(len(words)):
                for j in range(i + 1, min(i + 8, len(words)) + 1):
                    part = words[i:j]
                    normalize = lambda s: "".join(c for c in s.lower() if c.isalnum())
                    if normalize(" ".join(w["text"] for w in part)) != normalize(label):
                        continue
                    x = min(int(w["left"]) for w in part)
                    y = min(int(w["top"]) for w in part)
                    width = max(int(w["left"]) + int(w["width"]) for w in part) - x
                    height = max(int(w["top"]) + int(w["height"]) for w in part) - y
                    if not right or x > 1015:
                        return x + width // 2, y + height // 2
        return None

    def click(label, right=True):
        ui.click(*find(label, right))
        time.sleep(.4)

    def wheel(direction, count):
        XT.XTestFakeMotionEvent(ui.d, -1, 1200, 740, 0)
        for _ in range(count):
            XT.XTestFakeButtonEvent(ui.d, direction, 1, 0)
            XT.XTestFakeButtonEvent(ui.d, direction, 0, 0)
            X.XFlush(ui.d)
            time.sleep(.06)
        time.sleep(.5)

    def words(path):
        return sp.check_output(["tesseract", path, "stdout", "--psm", "11"],
                               text=True, stderr=sp.DEVNULL).lower()

    editor["palette"](ui, "compose")
    ui.click(1211, 66)
    click("Reader preview")
    shot("reader")
    click("Start preview")
    if args.finding:
        click("Viewpoint and review")
        # The narrow inspector combines this button with the adjacent combo
        # in OCR. Its position is stable immediately after opening the section.
        _, y = find("Branch")
        ui.click(1215, y)
        time.sleep(.5)
        shot("review-preview")
        assert not posts
        click("Send")
        deadline = time.monotonic() + 8
        while not posts and time.monotonic() < deadline:
            time.sleep(.1)
        shot("findings")
        scene = root / "project-first/manuscript" / (first_scene + ".md")
        before = scene.read_bytes()
        assert before.count(b"Return") == 1
        click("Dismiss")
        shot("dismissed")
        assert scene.read_bytes() == before
        if args.finding in ("fact", "relationship"):
            from qt_route_proposals import propose
            propose(ui, click, shot, root, args.finding)
        else:
            if args.finding == "stale":
                scene.write_bytes(before + b"\nExternal edit.\n")
            click("Approve passage replacement")
            shot("decision")
            time.sleep(1)
            expected = before + b"\nExternal edit.\n" if args.finding == "stale" else before.replace(b"Return", b"Homecoming", 1)
            assert scene.read_bytes() == expected, (scene.read_bytes(), expected)
        assert len(posts) == 1
        payload = posts[0]
        assert not payload.get("tools") and len(payload["messages"]) == 2
        assert "UNVISITED_SENTINEL" not in json.dumps(payload)
        (args.output / "request.json").write_text(json.dumps(payload, indent=2))
    else:
        if args.discovery:
            click("Dock")
            click("Home")
            shot("merged-route")
            click("Compare paths")
            click("Discovery across all paths")
            shot("discovery")
            reports = words(args.output / "discovery.png")
            for i in range(3):
                wheel(5, 3)
                reports += words(shot("discovery-scroll-" + str(i)))
            assert all(word in reports for word in ("always", "sometimes", "never")), reports
            click("Current route evidence")
            current = words(shot("current-route"))
            assert "author continuity on this route" in current and "spare oar" in current, current
            assert "brass key" not in current and "impossible" not in current, current
            # The report is author-only and must never enter the reader request.
        click("Viewpoint and review")
        click("Show viewpoint")
        shot("viewpoint")
        ui.click(*find("Ask about this viewpoint"))
        question = "What does the rising tide reveal?"
        for c in question:
            if c.isupper():
                ui.key(c.lower(), "Shift_L")
            elif c == "?":
                ui.key("slash", "Shift_L")
            else:
                ui.key({" ": "space"}.get(c, c))
            time.sleep(.04)
        click("Preview question")
        shot("preview-question")
        assert not posts
        click("Send question to")
        deadline = time.monotonic() + 8
        while not posts and time.monotonic() < deadline:
            time.sleep(.1)
        shot("sent")
        assert len(posts) == 1, posts
        payload = posts[0]
        assert not payload.get("tools") and len(payload["messages"]) == 2, payload
        text = json.dumps(payload, ensure_ascii=False)
        content = json.loads(payload["messages"][1]["content"][0]["text"])
        assert content["question"] == question, content
        assert "Knowledge for the reader:" in content["viewpoint_report"] and "rising" in content["viewpoint_report"], content
        for secret in ("UNVISITED_SENTINEL", "spare oar", "brass key", "falling", "impossible", "discarded"):
            assert secret not in text, text
        (args.output / "request.json").write_text(json.dumps(payload, indent=2))
assert original == {p.relative_to(args.book): p.read_bytes() for p in args.book.rglob("*") if p.is_file()}
print("PASS isolated route finding " + args.finding if args.finding else
      "PASS isolated discovery and viewpoint question" if args.discovery else "PASS isolated viewpoint question")
