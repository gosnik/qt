#!/usr/bin/env python3
"""Check Story Memory preview reasons and the separately reviewed loopback payload."""
import argparse
import csv
import hashlib
import io
import json
from pathlib import Path
import runpy
import subprocess as sp
import time

from qt_novelist import install
from qt_xvfb import X, XT

parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("binary", type=Path)
parser.add_argument("output", type=Path)
parser.add_argument("cli", type=Path)
parser.add_argument("--world", action="store_true", help="review a private World-state citation")
parser.add_argument("--impact", action="store_true", help="inspect direct library source drift in revision history")
parser.add_argument("--route-privacy", action="store_true",
                    help="Approve and replay a private Harlowe note before reviewing linear context")
args = parser.parse_args()
if args.route_privacy and (args.impact or args.world):
    parser.error("--route-privacy exercises the reader request separately")
if args.impact:
    args.world = True
out = args.output.resolve()
out.mkdir(parents=True, exist_ok=True)
editor = runpy.run_path(str(Path(__file__).with_name("measure-editor.py")))
install(editor, args.cli)
scope = editor["desktop"].__wrapped__.__globals__
activate = scope["fixture"]
excerpt = "Café lantern shines."
earlier = ("PRIVATE_BEFORE " + excerpt + " PRIVATE_AFTER\n") if args.world else "The lantern was dark.\n"
working = "A ferry crossed the quiet water.\n"
summary = "APPROVED_LANTERN_SUMMARY"
posts = []
route_record = None
route_bytes = None


def fixture(root, port, source):
    global route_record, route_bytes
    home = activate(root, port, source)
    if args.route_privacy:
        twine = runpy.run_path(str(Path(__file__).with_name("check-twine-discovery.py")))
        route_record = twine["check"](args.binary.resolve(), args.cli.resolve(), out / "route",
                                      memory=True, prepared=(root, home))
        route_bytes = route_record.read_bytes()
        assert json.loads(route_bytes)["claim"] == {
            "property": "signalmark", "value": "authornote", "approved": True
        }
        assert not posts, "Route approval or replay sent a request"
    project = root / "project-first"
    book = {
        "project": True, "title": "Crossing", "scenes": [
            {"id": "scene-001", "file": "Breakwater.md", "title": "Breakwater"},
            {"id": "scene-002", "file": "Fog.md", "title": "Fog"},
        ],
    }
    (project / "novel.json").write_text(json.dumps(book))
    (project / "Breakwater.md").write_text(earlier)
    (project / "Fog.md").write_text(working)
    if args.world:
        for scene in book["scenes"]:
            scene["day"] = 0
        (project / "novel.json").write_text(json.dumps(book))
        start = earlier.index(excerpt)
        digest = hashlib.sha256(earlier.encode()).hexdigest()
        change = dict(property="Lantern state", value="Lit", day=0, audience="World",
                      scene="scene-001", span=[start, start + len(excerpt)],
                      revision=digest, reveal="scene-001")
        stage = dict(change=change, previous=None, source_position=0, source_day=0,
                     reveal_position=0, reveal_day=0, reveal_revision=digest)
        events = [dict(actor="author", time="2026-12-30T00:00:00Z", action=action)
                  for action in ({"Stage": stage}, {"Decide": {"id": 1, "status": "Approved"}})]
        ledger = project / ".qt/novelist/story-ledger.json"
        ledger.parent.mkdir(parents=True, exist_ok=True)
        ledger.write_text(json.dumps(dict(schema=1, events=events)))
    library = project / ".qt/novelist/story-memory-library.json"
    library.parent.mkdir(parents=True, exist_ok=True)
    library.write_text(json.dumps({"revision": 1, "entries": [{
        "kind": "Scene", "label": "Lantern", "text": summary, "reveal": "scene-001",
        "sources": [{"scene": "scene-001", "digest": hashlib.sha256(earlier.encode()).hexdigest()}],
    }]}))
    if args.impact:
        library.write_text(json.dumps({"revision": 1, "entries": [
            {"kind": "Scene", "label": "BREAKWATER_SUMMARY", "text": "PRIVATE_SUMMARY_TEXT",
             "reveal": "scene-001", "sources": [{"scene": "scene-001",
             "digest": hashlib.sha256(earlier.encode()).hexdigest()}]},
            {"kind": "Example", "label": "BREAKWATER_EXAMPLE", "text": excerpt,
             "reveal": "scene-001", "sources": [{"scene": "scene-001",
             "digest": hashlib.sha256(earlier.encode()).hexdigest(),
             "span": [start, start + len(excerpt)]}]},
            {"kind": "Scene", "label": "FOG_UNAFFECTED_SUMMARY", "text": "UNRELATED_PRIVATE_TEXT",
             "reveal": "scene-002", "sources": [{"scene": "scene-002",
             "digest": hashlib.sha256(working.encode()).hexdigest()}]},
        ]}))
        # Change the saved source only after the library pinned its old revision.
        (project / "Breakwater.md").write_text(earlier + "CHANGED_PRIVATE_PROSE\n")
    return home


def respond(handler):
    if handler.path != "/v1/chat/completions":
        handler.send_error(404)
        return
    posts.append(json.loads(handler.rfile.read(int(handler.headers["Content-Length"]))))
    handler.send_response(200)
    handler.send_header("Content-Type", "text/event-stream")
    handler.end_headers()
    handler.wfile.write(b'data: {"choices":[{"delta":{"content":"A reply."},"finish_reason":"stop"}]}\n\ndata: [DONE]\n\n')


scope["fixture"] = fixture
editor["Stream"].do_POST = respond
with editor["desktop"](args.binary.resolve(), 60) as (ui, display, _, root):
    def shot(name):
        time.sleep(.7)
        path = out / (name + ".png")
        sp.run(["import", "-display", display, "-window", hex(ui.win), path], check=True)
        return path

    def rows(path):
        crop = sp.check_output(["convert", path, "-crop", "390x880+930+0", "-resize", "200%", "png:-"])
        tsv = sp.check_output(["tesseract", "stdin", "stdout", "--psm", "11", "tsv"],
                              input=crop, stderr=sp.DEVNULL).decode()
        return [r for r in csv.DictReader(io.StringIO(tsv), delimiter="\t") if r["text"].strip()]

    def locate(label, path):
        words = rows(path)
        norm = lambda s: "".join(c for c in s.lower() if c.isalnum())
        candidates = []
        for i in range(len(words)):
            for n in range(1, min(6, len(words) - i) + 1):
                part = words[i:i+n]
                if max(int(r["top"]) for r in part) - min(int(r["top"]) for r in part) > 35:
                    continue
                found = norm(" ".join(r["text"] for r in part))
                if norm(label) in found:
                    x = min(int(r["left"]) for r in part)
                    y = min(int(r["top"]) for r in part)
                    right = max(int(r["left"]) + int(r["width"]) for r in part)
                    bottom = max(int(r["top"]) + int(r["height"]) for r in part)
                    candidates.append((len(found) - len(norm(label)), n,
                                       (930 + (x + right) // 4, (y + bottom) // 4)))
        return min(candidates)[2] if candidates else None

    def click(label, scroll=False):
        for _ in range(8 if scroll else 1):
            path = shot("search")
            pos = locate(label, path)
            if pos and (label not in ("Working passage", "Scene Lantern") or pos[1] < 760):
                ui.click(1036 if label in ("Working passage", "Scene Lantern") else pos[0], pos[1])
                time.sleep(.5)
                return
            XT.XTestFakeMotionEvent(ui.d, -1, 1200, 730, 0)
            for _ in range(3):
                XT.XTestFakeButtonEvent(ui.d, 5, 1, 0)
                XT.XTestFakeButtonEvent(ui.d, 5, 0, 0)
                X.XFlush(ui.d)
                time.sleep(.07)
        raise AssertionError(f"Missing control: {label}")

    editor["palette"](ui, "fog")
    editor["palette"](ui, "compose")
    editor["palette"](ui, [*"story", "space", *"memory"])
    if args.impact:
        project = root / "project-first"
        protected = [p for p in project.rglob("*") if p.is_file()]
        original = {p: p.read_bytes() for p in protected}
        click("State changes", scroll=True)
        click("Load state changes", scroll=True)
        click("History", scroll=True)
        click("Compare saved state", scroll=True)
        # Capture the whole comparison in the narrow dock, including rows
        # below the decision history. Keep all screenshots as evidence.
        pages = []
        for n in range(9):
            path = shot(f"impact-{n}")
            crop = sp.check_output(["convert", path, "-crop", "390x880+930+0", "-resize", "200%", "png:-"])
            pages.append(sp.check_output(["tesseract", "stdin", "stdout", "--psm", "6"],
                                         input=crop, stderr=sp.DEVNULL).decode())
            XT.XTestFakeMotionEvent(ui.d, -1, 1200, 730, 0)
            for _ in range(2):
                XT.XTestFakeButtonEvent(ui.d, 5, 1, 0)
                XT.XTestFakeButtonEvent(ui.d, 5, 0, 0)
                X.XFlush(ui.d)
                time.sleep(.07)
        import re
        normalize = lambda text: " ".join(text.lower().split())
        combined = normalize("\n".join(pages))
        assert "breakwater_summary" in combined and "breakwater_example" in combined, combined
        assert "source changed or unavailable" in combined, combined
        for label in ("breakwater_summary", "breakwater_example"):
            assert re.search(re.escape(label) + r"\W+(?:breakwater\W+)?source changed or unavailable\W+breakwater", combined), combined
        for private in ("fog_unaffected_summary", "unrelated_private_text", "private_summary_text",
                        "private_before", "private_after", "café lantern shines", "changed_private_prose"):
            assert private not in combined, private
        assert not posts, posts
        assert original == {p: p.read_bytes() for p in protected}
        (out / "impact-ocr.txt").write_text("\n\n".join(pages))
        print("PASS: direct source drift identifies affected entries without private prose or writes")
        raise SystemExit(0)
    if args.world:
        project = root / "project-first"
        protected = [project / p for p in ("novel.json", "Breakwater.md", "Fog.md",
                                            ".qt/novelist/story-ledger.json")]
        original = {p: p.read_bytes() for p in protected}
        click("Plan", scroll=True)
        click("World state", scroll=True)
        click("Include private state", scroll=True)
        click("Preview story context", scroll=True)
        shot("world-preview")
        click("2 Private state", scroll=True)
        click("Preview cited words", scroll=True)
        XT.XTestFakeMotionEvent(ui.d, -1, 1200, 730, 0)
        for _ in range(4):
            XT.XTestFakeButtonEvent(ui.d, 5, 1, 0)
            XT.XTestFakeButtonEvent(ui.d, 5, 0, 0)
            X.XFlush(ui.d)
            time.sleep(.07)
        cited = shot("world-cited")
        quote_pos = locate("lantern shines", cited)
        assert quote_pos, "Cited words missing from local preview"
        assert not posts
        # The focused button border can confuse word-level OCR.
        ui.click(1100, quote_pos[1] + 25)
        removed = shot("world-removed")
        assert not locate("lantern shines", removed), "Citation remained after removal"
        click("Preview cited words", scroll=True)
        shot("world-restored")
        assert not posts
        click("Send reviewed context", scroll=True)
        deadline = time.monotonic() + 12
        while not posts and time.monotonic() < deadline:
            time.sleep(.1)
        assert len(posts) == 1, posts
        body = json.dumps(posts[0], ensure_ascii=False)
        assert body.count(excerpt) == 1, body
        assert "PRIVATE_BEFORE" not in body and "PRIVATE_AFTER" not in body, body
        assert original == {p: p.read_bytes() for p in protected}
        (out / "requests.json").write_text(json.dumps(posts, indent=2, ensure_ascii=False))
        print("PASS: private World citation reviewed, removed, restored and sent once")
        raise SystemExit(0)
    click("Summaries")
    click("Preview story context", scroll=True)
    shot("preview")
    click("Working passage", scroll=True)
    expanded = shot("working-expanded")
    assert locate("Selected for this request", expanded), "Working reason missing"
    click("Scene Lantern", scroll=True)
    expanded = shot("summary-expanded")
    assert locate("Approved summary", expanded) or locate("Matches your search", expanded), "Summary reason missing"
    assert not posts
    click("Send reviewed context", scroll=True)
    deadline = time.monotonic() + 12
    while not posts and time.monotonic() < deadline:
        time.sleep(.1)
    assert len(posts) == 1, posts
    body = json.dumps(posts, ensure_ascii=False)
    assert working.strip() in body and summary in body, body
    for label in ("Selected for this request", "Approved summary", "Matches your search"):
        assert label not in body, label
    assert (root / "project-first/Fog.md").read_text() == working
    if args.route_privacy:
        assert route_record.read_bytes() == route_bytes
        markers = ("signalmark", "authornote", "the harbour is quiet", "bracken pier", "quay")
        assert not posts[0].get("tools")
        payload = json.loads(posts[0]["messages"][1]["content"][0]["text"])
        assert "Reader" in payload["scope"]
        assert [s["text"] for s in payload["sections"]] == [working, summary]
        assert not any(marker in body.casefold() for marker in markers)
        for item in (root / "project-first").rglob("*"):
            if item.is_file():
                data = item.read_bytes().lower()
                assert not any(marker.encode() in data for marker in markers[:2]), item
        (out / "privacy.json").write_text(json.dumps(dict(
            binary=hashlib.sha256(args.binary.read_bytes()).hexdigest(),
            approved_and_replayed=True, route_record_unchanged=True,
            project_clear=True, requests=len(posts), private_markers_absent=True,
            working_prose_present=True, approved_summary_present=True), indent=2) + "\n")
    (out / "requests.json").write_text(json.dumps(posts, indent=2, ensure_ascii=False))
print("PASS: preview reasons visible and absent from the reviewed loopback request")
