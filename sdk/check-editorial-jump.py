"""Check cited Story Memory suggestions with an isolated loopback model."""
import argparse
import csv
import hashlib
import io
import json
import os
from pathlib import Path
import runpy
import subprocess as sp
import time
import threading

from qt_novelist import copy, install

parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("binary", type=Path)
parser.add_argument("output", type=Path)
parser.add_argument("cli", type=Path)
parser.add_argument("--extract", action="store_true")
parser.add_argument("--continuity", action="store_true", help="Check private character-scoped Continuity and source jumps")
parser.add_argument("--curate", action="store_true", help="Stage and approve a private extracted speaker proposal")
parser.add_argument("--curate-stale", action="store_true", help="Change the source before staging the private draft")
parser.add_argument("--revoke", action="store_true")
parser.add_argument("--companion", action="store_true")
parser.add_argument("--during", choices=["edit", "undo", "revoke"])
args = parser.parse_args()
if args.continuity and (args.extract or args.curate or args.curate_stale or args.revoke or args.during not in (None, "revoke") or args.companion):
    parser.error("--continuity cannot be combined with other modes")
if args.curate and (not args.extract or args.revoke or args.during or args.companion):
    parser.error("--curate requires --extract and cannot be combined with other modes")
if args.curate_stale and not args.curate:
    parser.error("--curate-stale requires --curate")
if args.during == "revoke" and (not (args.extract or args.continuity) or args.revoke or args.companion):
    parser.error("--during revoke requires --extract or --continuity and cannot be combined with --revoke or --companion")
args.output.mkdir(parents=True, exist_ok=True)
editor = runpy.run_path(str(Path(__file__).with_name("measure-editor.py")))
posts = []
started = threading.Event()
release = threading.Event()


def respond(handler):
    if handler.path != "/v1/chat/completions":
        handler.send_error(404)
        return
    posts.append(json.loads(handler.rfile.read(int(handler.headers["Content-Length"]))))
    started.set()
    if args.during and not release.wait(15):
        handler.send_error(504)
        return
    handler.send_response(200)
    handler.send_header("Content-Type", "text/event-stream")
    handler.end_headers()
    answer = {"findings": [
        {"quote": "North wind", "advice": "Listen for the change of pace."},
        {"quote": "Café", "advice": "Check the recurring image."},
        {"quote": "quiet tide", "advice": "Consider the final beat."},
    ]}
    if args.extract:
        answer = {"findings": [
            {"kind": "speaker", "quote": "North wind", "proposal": "Ada"},
            {"kind": "event", "quote": "The bell rang", "proposal": "A signal sounded"},
        ]}
    data = json.dumps({"choices": [{"delta": {"content": json.dumps(answer)}}]})
    handler.wfile.write(("data: " + data + "\n\n").encode())
    handler.wfile.write(b'data: {"choices":[{"delta":{},"finish_reason":"stop"}]}\n\ndata: [DONE]\n\n')


install(editor, args.cli)
if args.curate or args.during == "revoke" or args.continuity:
    scope = editor["desktop"].__wrapped__.__globals__
    activate = scope["fixture"]

    def managed_fixture(root, port, source):
        home = activate(root, port, source)
        project = root / "project-first"
        (project / "novel.json").write_text(json.dumps({
            "project": True, "title": "Editorial fixture",
            "scenes": [{"id": "scene-001", "file": "article.md", "title": "Arrival"}],
        }))
        if args.continuity and args.during == "revoke":
            earlier = "Ada heard the bell. Jo watched the gull.\n"
            (project / "earlier.md").write_text(earlier)
            (project / "novel.json").write_text(json.dumps({
                "project": True, "title": "Editorial fixture",
                "scenes": [
                    {"id": "scene-001", "file": "earlier.md", "title": "Earlier", "day": 0},
                    {"id": "scene-002", "file": "article.md", "title": "Arrival", "day": 0},
                ],
            }))
            (project / "story").mkdir(exist_ok=True)
            (project / "story/notes.json").write_text(json.dumps({"schema": 1, "notes": [
                {"id": "ada-bell", "kind": "fact", "claim": "ADA_BELL_DISCLOSURE",
                 "state": "approved", "sources": [{"scene": "scene-001"}],
                 "known_by": [{"character": "Ada", "scene": "scene-001"}]},
                {"id": "jo-gull", "kind": "fact", "claim": "JO_GULL_SECRET",
                 "state": "approved", "sources": [{"scene": "scene-001"}],
                 "known_by": [{"character": "Jo", "scene": "scene-001"}]},
                {"id": "reader", "kind": "fact", "claim": "READER_ONLY_SECRET",
                 "state": "approved", "sources": [{"scene": "scene-001"}],
                 "reader_at": ["scene-001"]},
            ]}))
        return home

    scope["fixture"] = managed_fixture
editor["Stream"].do_POST = respond
with editor["desktop"](args.binary.resolve(), 60) as (ui, display, _, root):
    path = root / "project-first/article.md"
    raw = "Café 🌊. North wind. Café doors. A quiet tide.\n"
    if args.extract:
        raw = 'Café 🌊. “North wind,” said Ada. The bell rang.\n'
    if args.extract or args.continuity:
        (path.parent / "style.md").write_text("PRIVATE_STYLE_SENTINEL")
    path.write_text(raw)

    def shot(name):
        time.sleep(.8)
        sp.run(["import", "-display", display, "-window", hex(ui.win),
                args.output / (name + ".png")], check=True)

    def words(name):
        return sp.check_output(["tesseract", args.output / (name + ".png"), "stdout",
                                "--psm", "11"], text=True, stderr=sp.DEVNULL).lower()

    def press(label, index=0):
        time.sleep(.55)
        image = sp.check_output(["import", "-display", display, "-window", hex(ui.win), "png:-"])
        data = sp.check_output(["tesseract", "stdin", "stdout", "--psm", "11", "tsv"],
                               input=image, stderr=sp.DEVNULL).decode()
        matches = [row for row in csv.DictReader(io.StringIO(data), delimiter="\t")
                   if int(row["left"]) > 1010 and row["text"].lower() == label.lower()]
        assert len(matches) > index, label
        row = matches[index]
        ui.click(int(row["left"]) + int(row["width"]) // 2, int(row["top"]) + int(row["height"]) // 2)

    def press_phrase(label):
        from qt_xvfb import X, XT
        norm = lambda s: "".join(c for c in s.lower() if c.isalnum())
        for _ in range(8):
            time.sleep(.55)
            image = sp.check_output(["import", "-display", display, "-window", hex(ui.win), "png:-"])
            data = sp.check_output(["tesseract", "stdin", "stdout", "--psm", "11", "tsv"],
                                   input=image, stderr=sp.DEVNULL).decode()
            rows = [r for r in csv.DictReader(io.StringIO(data), delimiter="\t")
                    if r["text"].strip() and int(r["left"]) > 1010]
            for i in range(len(rows)):
                for n in range(1, min(6, len(rows) - i) + 1):
                    part = rows[i:i+n]
                    if max(int(r["top"]) for r in part) - min(int(r["top"]) for r in part) > 18:
                        continue
                    if norm(" ".join(r["text"] for r in part)) == norm(label):
                        left = min(int(r["left"]) for r in part)
                        right = max(int(r["left"]) + int(r["width"]) for r in part)
                        top = min(int(r["top"]) for r in part)
                        bottom = max(int(r["top"]) + int(r["height"]) for r in part)
                        ui.click((left + right)//2, (top + bottom)//2)
                        return
            XT.XTestFakeMotionEvent(ui.d, -1, 1200, 730, 0)
            for _ in range(3):
                XT.XTestFakeButtonEvent(ui.d, 5, 1, 0)
                XT.XTestFakeButtonEvent(ui.d, 5, 0, 0)
                X.XFlush(ui.d)
                time.sleep(.07)
        raise AssertionError(f"Missing control: {label}")

    editor["palette"](ui, "article")
    editor["palette"](ui, "compose")
    shot("active")
    if args.continuity:
        editor["palette"](ui, [*"story", "space", *"memory"])
        press_phrase("Continuity")
        press_phrase("Character")
        press_phrase("Viewpoint name")
        ui.key("a", "Shift_L")
        ui.key("d")
        ui.key("a")
        if args.during == "revoke":
            press_phrase("Disclosed facts")
        shot("continuity-character")
        press_phrase("Preview story context")
        shot("continuity-preview")
        assert not posts
        press_phrase("Send reviewed context")
        if args.during == "revoke":
            try:
                assert started.wait(6), "No reviewed Continuity request"
                before = {p: p.read_bytes() for p in path.parent.rglob("*")
                          if p.is_file() and ".qt" not in p.relative_to(path.parent).parts}
                env = dict(HOME=str(root), QT_CODING_AGENT_DIR=str(root / "qt"), PATH=os.environ["PATH"])
                sp.run([args.cli.resolve(), "workbench", "revoke", "example.novelist.workbench"],
                       cwd=path.parent, env=env, check=True)
            finally:
                release.set()
            time.sleep(1.5)
        deadline = time.monotonic() + 10
        while len(posts) < 1 and time.monotonic() < deadline:
            time.sleep(.1)
        assert len(posts) == 1, "No reviewed Continuity request"
        shot("continuity-feedback")
        payload = posts[0]
        assert not payload.get("tools") and len(payload["messages"]) == 2
        assert "PRIVATE_STYLE_SENTINEL" not in str(payload), payload
        content = payload["messages"][-1]["content"]
        if isinstance(content, list):
            assert len(content) == 1 and content[0]["type"] == "text", content
            content = content[0]["text"]
        request = json.loads(content)
        assert "Character" in request["scope"] and "Ada" in request["scope"], request
        if args.during == "revoke":
            assert request["sections"][0]["text"] == raw, request
            assert "ADA_BELL_DISCLOSURE" in content, request
            assert all(marker not in content for marker in
                       ("JO_GULL_SECRET", "READER_ONLY_SECRET", "PRIVATE_STYLE_SENTINEL")), request
            feedback = words("continuity-feedback")
            assert any(word in feedback for word in ("unavailable", "revoked", "disabled")), feedback
            assert "show in draft" not in feedback and "listen for the change" not in feedback, feedback
            assert all(p.read_bytes() == data for p, data in before.items())
            assert len(posts) == 1 and path.read_text() == raw
            assert not (path.parent / ".qt/novelist/story-ledger.json").exists()
            print("PASS scoped Continuity POST, revoked reply refused, source files unchanged")
            raise SystemExit(0)
        assert [s["text"] for s in request["sections"]] == [raw], request
        feedback = words("continuity-feedback")
        assert "show in draft" in feedback, feedback
        press("Show")
        shot("continuity-source")
        assert copy(ui, display) == "North wind"
        assert path.read_text() == raw and len(posts) == 1
        assert (path.parent / "style.md").read_text() == "PRIVATE_STYLE_SENTINEL"
        print("PASS character Continuity excludes private style, reviewed POST and source jump")
        raise SystemExit(0)
    if args.companion:
        ui.click(1100, 224)
    else:
        editor["palette"](ui, [*"story", "space", *"memory"])
    shot("memory")
    press("Speakers") if args.extract else ui.click(1050, 147)
    shot("style")
    press("Preview") if args.extract else ui.click(1090, 356)
    shot("preview")
    assert not posts
    press("Send") if args.extract else ui.click(1100, 628)
    if args.during:
        try:
            assert started.wait(6), "No reviewed request"
            if args.during == "revoke":
                novel = path.parent / "novel.json"
                novel_before = novel.read_bytes()
                env = dict(HOME=str(root), QT_CODING_AGENT_DIR=str(root / "qt"), PATH=os.environ["PATH"])
                sp.run([args.cli.resolve(), "workbench", "revoke", "example.novelist.workbench"],
                       cwd=path.parent, env=env, check=True)
            else:
                ui.click(421, 211)
                time.sleep(.25)
                ui.key("Home", "Control_L")
                time.sleep(.2)
                before = ui.pixels(288, 185, 400, 28)
                ui.key("x")
                time.sleep(.3)
                assert ui.pixels(288, 185, 400, 28) != before, "Edit never painted"
                assert path.read_text() == raw, "Expected a still-unsaved change"
                if args.during == "undo":
                    ui.key("z", "Control_L")
                    time.sleep(.3)
        finally:
            release.set()
        time.sleep(1)
    shot("feedback")
    assert len(posts) == 1

    feedback = words("feedback")
    if args.curate:
        ledger = path.parent / ".qt/novelist/story-ledger.json"
        assert not ledger.exists() and "possible speaker" in feedback
        press_phrase("Review as memory")
        shot("curation-draft")
        draft = words("curation-draft")
        assert "author only" in draft and "property" in draft and "ada" in draft, draft
        assert not ledger.exists() and len(posts) == 1
        press_phrase("Discard draft")
        shot("curation-discarded")
        assert not ledger.exists() and path.read_text() == raw and len(posts) == 1
        press_phrase("Speakers & events")
        press_phrase("Preview story context")
        press_phrase("Send reviewed context")
        if args.during == "revoke":
            try:
                assert started.wait(6), "No reviewed Continuity request"
                before = {p: p.read_bytes() for p in path.parent.rglob("*")
                          if p.is_file() and ".qt" not in p.relative_to(path.parent).parts}
                env = dict(HOME=str(root), QT_CODING_AGENT_DIR=str(root / "qt"), PATH=os.environ["PATH"])
                sp.run([args.cli.resolve(), "workbench", "revoke", "example.novelist.workbench"],
                       cwd=path.parent, env=env, check=True)
            finally:
                release.set()
            time.sleep(1.5)
        deadline = time.monotonic() + 10
        while len(posts) < 2 and time.monotonic() < deadline:
            time.sleep(.1)
        assert len(posts) == 2
        press_phrase("Review as memory")
        shot("curation-fresh")
        pos_image = sp.check_output(["import", "-display", display, "-window", hex(ui.win), "png:-"])
        data = sp.check_output(["tesseract", "stdin", "stdout", "--psm", "11", "tsv"],
                               input=pos_image, stderr=sp.DEVNULL).decode()
        field = next((r for r in csv.DictReader(io.StringIO(data), delimiter="\t")
                      if int(r["left"]) > 1010 and r["text"].lower().startswith("property")), None)
        assert field, "Property input missing"
        ui.click(int(field["left"]) + int(field["width"])//2, int(field["top"]) + int(field["height"])//2)
        ui.key("a", "Control_L")
        for c in "Speaker":
            ui.key(c.lower(), "Shift_L" if c.isupper() else None)
            time.sleep(.04)
        if args.curate_stale:
            path.write_text(raw + "External change.\n")
        press_phrase("Stage for review")
        shot("curation-staged")
        if args.curate_stale:
            result = words("curation-staged")
            assert not ledger.exists(), "Stale source was staged"
            assert any(word in result for word in ("changed", "stale", "source")), result
            assert len(posts) == 2 and path.read_text() == raw + "External change.\n"
            print("PASS changed source refused before private staging")
            raise SystemExit(0)
        deadline = time.monotonic() + 5
        while not ledger.exists() and time.monotonic() < deadline:
            time.sleep(.1)
        assert ledger.exists(), "No staged private ledger"
        staged = json.loads(ledger.read_text())
        assert staged["schema"] == 1 and len(staged["events"]) == 1, staged
        event = staged["events"][0]
        assert event["actor"] == "author", event
        change = event["action"]["Stage"]["change"]
        start = raw.index("North wind")
        assert change == {
            "property": "Speaker", "value": "Ada", "day": 0, "audience": "Author",
            "scene": "scene-001", "span": [start, start + len("North wind")],
            "revision": hashlib.sha256(raw.encode()).hexdigest(), "reveal": "scene-001",
        }, change
        assert raw[change["span"][0]:change["span"][1]] == "North wind"
        press_phrase("Approve")
        shot("curation-approved")
        deadline = time.monotonic() + 5
        while "Approved" not in ledger.read_text() and time.monotonic() < deadline:
            time.sleep(.1)
        saved = json.loads(ledger.read_text())
        assert saved["schema"] == 1 and len(saved["events"]) == 2, saved
        assert saved["events"][0] == event
        assert saved["events"][1]["actor"] == "author"
        assert saved["events"][1]["action"] == {"Decide": {"id": 1, "status": "Approved"}}, saved
        assert path.read_text() == raw and len(posts) == 2
        print("PASS private draft discard, fresh extraction, stage and separate approval")
        raise SystemExit(0)
    if args.during:
        assert "show in draft" not in feedback and "editorial suggestions" not in feedback, feedback
        if args.during == "revoke":
            assert "unavailable" in feedback or "revoked" in feedback or "disabled" in feedback, feedback
            assert novel.read_bytes() == novel_before, "Manuscript metadata changed"
            assert not list(path.parent.glob(".qt/novelist/*")), "Private ledger was written"
        else:
            assert "changed" in feedback or "fresh" in feedback, feedback
        if args.during == "edit":
            ui.key("z", "Control_L")
            time.sleep(.4)
            ui.key("s", "Control_L")
        deadline = time.monotonic() + 5
        while path.read_text() != raw and time.monotonic() < deadline:
            time.sleep(.1)
        assert path.read_text() == raw and len(posts) == 1, (path.read_text(), len(posts))
        if args.during != "revoke":
            assert not (path.parent / "novel.json").exists()
        print("PASS obsolete suggestions refused after in-flight", args.during)
        raise SystemExit(0)
    if args.extract:
        payload = posts[0]
        assert not payload.get("tools") and len(payload["messages"]) == 2
        assert "PRIVATE_STYLE_SENTINEL" not in str(payload)
        content = payload["messages"][-1]["content"]
        if isinstance(content, list):
            assert len(content) == 1 and content[0]["type"] == "text", content
            content = content[0]["text"]
        request = json.loads(content)
        assert [s["text"] for s in request["sections"]] == [raw]
        assert "possible speaker" in feedback and "possible event" in feedback, feedback
        press("Show")
        shot("speaker")
        assert copy(ui, display) == "North wind"
        press("Keep")
        shot("kept")
        assert "kept" in words("kept")
        press("Show", 1)
        shot("event")
        assert copy(ui, display) == "The bell rang"
        if args.revoke:
            env = dict(HOME=str(root), QT_CODING_AGENT_DIR=str(root / "qt"), PATH=os.environ["PATH"])
            sp.run([args.cli.resolve(), "workbench", "revoke", "example.novelist.workbench"],
                   cwd=path.parent, env=env, check=True)
        press("Dismiss", 1)
        shot("decision")
        final = words("decision")
        if args.revoke:
            assert "unavailable" in final and "show in draft" not in final, final
        else:
            # Selected buttons are tinted. Isolate the lettering from the fill
            # and check the decision under each individual proposal.
            panel = sp.check_output(["convert", args.output / "decision.png",
                                     "-gravity", "East", "-crop", "300x880+0+0",
                                     "-resize", "300%", "-colorspace", "gray",
                                     "-negate", "-threshold", "52%", "png:-"])
            review = sp.check_output(["tesseract", "stdin", "stdout", "--psm", "6"],
                                     input=panel, stderr=sp.DEVNULL).decode().lower()
            speaker, event = review.rsplit("possible event", 1)
            assert "kept" in speaker.rsplit("show in draft", 1)[1], review
            assert "dismissed" in event, review
        assert len(posts) == 1 and path.read_text() == raw
        assert not (path.parent / "novel.json").exists()
        print("PASS passage-only extraction, both source jumps and local decisions")
        raise SystemExit(0)
    assert feedback.count("show in draft") == 2 and "more than once" in feedback, feedback

    ui.click(1070, 462)
    shot("first")
    value = copy(ui, display)
    assert value == "North wind", repr(value)
    ui.click(1070, 651)
    shot("last")
    value = copy(ui, display)
    assert value == "quiet tide", repr(value)
    assert len(posts) == 1
    assert path.read_text() == raw
    assert not (path.parent / "novel.json").exists()
    if args.revoke:
        env = dict(HOME=str(root), QT_CODING_AGENT_DIR=str(root / "qt"), PATH=os.environ["PATH"])
        sp.run([args.cli.resolve(), "workbench", "revoke", "example.novelist.workbench"],
               cwd=path.parent, env=env, check=True)
        ui.click(1070, 462)
        shot("revoked")
        result = words("revoked")
        assert "unavailable" in result and "show in draft" not in result, result
    else:
        ui.key("x")
        shot("edited")
        assert "show in draft" not in words("edited")
        ui.key("z", "Control_L")
        time.sleep(2)
        assert path.read_text() == raw
    assert len(posts) == 1
    print("PASS single reviewed POST, Unicode jumps, duplicate refusal and invalidation")
