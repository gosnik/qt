#!/usr/bin/env python3
"""Verify Publisher claim evidence and optional advice in a disposable desktop project."""
import argparse
import csv
import hashlib
import io
import json
import os
from pathlib import Path
import runpy
import shutil
import signal
import subprocess as sp
import time
from qt_xvfb import Desktop, X, XT, child, window

p = argparse.ArgumentParser(description=__doc__)
p.add_argument("binary", type=Path)
p.add_argument("output", type=Path)
p.add_argument("cli", type=Path)
p.add_argument("--cut-fixture", type=Path, required=True, metavar="DIR", help="Directory containing title-cards.mp4")
p.add_argument("--advice", action="store_true", help="Check isolated provider advice and citation validation")
p.add_argument("--coverage", action="store_true", help="Inspect coverage and navigate to its first beat")
p.add_argument("--planned-claims", action="store_true", help="Review unsourced and sourced planned claims")
p.add_argument("--wide", action="store_true", help="Compare a narrow review with the same beat in a wide dock")
a = p.parse_args()
if sum((a.advice, a.coverage, a.planned_claims, a.wide)) > 1:
    p.error("Choose one gate")
out = a.output.resolve()
out.mkdir(parents=True, exist_ok=True)
editor = runpy.run_path(str(Path(__file__).with_name("measure-editor.py")))
scope = editor["desktop"].__wrapped__.__globals__
base = scope["fixture"]
fixtures = Path("sdk/fixtures/publisher").resolve()


def fixture(root, port, source):
    home = base(root, port, source)
    project = root / "project-first"
    shutil.copy2(fixtures / "title-cards.srt", project / "cut.srt")
    shutil.copy2(a.cut_fixture / "title-cards.mp4", project / "cut.mp4")
    env = dict(HOME=str(root), QT_CODING_AGENT_DIR=str(home), PATH=os.environ["PATH"])

    def cli(*args):
        return sp.check_output([a.cli.resolve(), "workbench", *map(str, args)],
                               cwd=project, env=env, text=True).strip()

    pkg = root / "publisher.wspkg"
    pin = cli("pack", Path("examples/workbenches/publisher").resolve(), pkg)
    cli("install", pkg, pin)
    cli("enable", pin)
    cli("activate", pin, "publisher.ui")
    projects = list((home / "workbenches/projects").glob("project-*.json"))
    assert len(projects) == 1, projects
    book = home / "workbenches/publisher/example.youtube.publisher" / (projects[0].stem + ".authoring.json")
    book.parent.mkdir(parents=True, exist_ok=True)
    beats = []
    for i, (title, line) in enumerate((
        ("Colour", "repeat two accents."),
        ("Grid", "Start with a shared left edge."),
        ("Type", "Give the title room to lead."),
    )):
        beats.append({
            "id": f"beat-{i}", "title": title, "line": line, "source": "facts.md" if i == 0 else "cut.srt",
            "seconds": 12, "cue": [2, 0, 1][i], "shots": [
                {"id": f"shot-{i}", "role": "Title card", "status": "Planned", "required": i == 1}
            ],
        })
    data = {"version": 1, "script": {"brief": "three design tips", "beats": beats},
            "history": [], "sources": {
                "cut.srt": hashlib.sha256((project / "cut.srt").read_bytes()).hexdigest()
            }}
    (project / "facts.md").write_text("the brand guide specifies exactly two blue accents.\n")
    data["sources"]["facts.md"] = hashlib.sha256((project / "facts.md").read_bytes()).hexdigest()
    book.write_text(json.dumps(data))
    return home


posts = []
reply = [""]
def respond(handler):
    assert handler.path == "/v1/chat/completions"
    posts.append(json.loads(handler.rfile.read(int(handler.headers["Content-Length"]))))
    handler.send_response(200)
    handler.send_header("Content-Type", "text/event-stream")
    handler.end_headers()
    handler.wfile.write(("data: " + json.dumps({"choices": [{"delta": {"content": reply[0]}}]}) + "\n\n").encode())
    handler.wfile.write(b'data: {"choices":[{"delta":{},"finish_reason":"stop"}]}\n\ndata: [DONE]\n\n')

scope["fixture"] = fixture
if a.advice:
    editor["Stream"].do_POST = respond
with editor["desktop"](a.binary.resolve(), 60) as (ui, display, server, root):
    def shot(name):
        time.sleep(.7)
        path = out / (name + ".png")
        sp.run(["import", "-display", display, "-window", hex(ui.win), path], check=True)
        return path

    def words(path):
        raw = sp.check_output(["tesseract", path, "stdout", "--psm", "11", "tsv"], stderr=sp.DEVNULL).decode()
        return [r for r in csv.DictReader(io.StringIO(raw), delimiter="\t") if r["text"].strip()]

    def locate(label, path):
        rows = words(path)
        norm = lambda s: "".join(c for c in s.lower() if c.isalnum())
        for i in range(len(rows)):
            for n in range(1, min(7, len(rows)-i)+1):
                part = rows[i:i+n]
                if max(int(r["top"]) for r in part)-min(int(r["top"]) for r in part)>25:
                    continue
                if norm(" ".join(r["text"] for r in part)) == norm(label) or (label in ("To check", "Missing shot") and norm(label) in norm(" ".join(r["text"] for r in part))):
                    return ((min(int(r["left"]) for r in part)+max(int(r["left"])+int(r["width"]) for r in part))//2,
                            (min(int(r["top"]) for r in part)+max(int(r["top"])+int(r["height"]) for r in part))//2)
        return None

    def click(label, name):
        path = shot(name)
        pos = locate(label, path)
        if not pos:
            raise AssertionError(f"Missing {label!r} in {path}")
        ui.click(*pos)
        time.sleep(.6)

    def crop_text(path, region):
        crop = sp.check_output(["convert", path, "-crop", region, "-resize", "200%", "png:-"])
        return sp.check_output(["tesseract", "stdin", "stdout", "--psm", "6"],
                               input=crop, stderr=sp.DEVNULL).decode().lower()

    def require(path, region, *labels):
        text = crop_text(path, region)
        for label in labels:
            assert label.lower() in text, (label, text, path)

    source = root / "project-first/cut.srt"
    original = source.read_bytes()
    shot("initial")
    click("Develop", "layout-menu")
    click("Show panel", "show-panel")
    click("YouTube Publisher", "publisher-tab")
    def type_text(text):
        for c in text:
            ui.key({".": "period", "-": "minus", " ": "space"}.get(c, c))
            time.sleep(.015)
    click("Files", "files-tab")
    ui.click(1030, 266); type_text("cut.mp4")
    ui.click(1030, 314); type_text("cut.srt")
    click("Prepare locally", "before-prepare")
    time.sleep(4)
    if a.planned_claims:
        click("Script & shots", "planned-script")
        click("Claims to check", "planned-claims")
        click("Mark claim", "planned-mark")
        marked = shot("planned-marked")
        require(marked, "390x700+930+140", "repeat two accents", "Source quote")
        click("Save reviewed script", "planned-before-save")
        time.sleep(2)
        book, = (root / "qt/workbenches/publisher/example.youtube.publisher").glob("*.authoring.json")
        data = json.loads(book.read_text())
        assert data["script"]["beats"][0]["claims"][0]["claim"] == "repeat two accents."
        assert data["script"]["beats"][0]["claims"][0]["quote"] == ""
        shot("planned-unsourced-saved")
        XT.XTestFakeMotionEvent(ui.d, -1, 1150, 750, 0)
        for _ in range(8):
            XT.XTestFakeButtonEvent(ui.d, 5, 1, 0)
            XT.XTestFakeButtonEvent(ui.d, 5, 0, 0)
        X.XFlush(ui.d)
        time.sleep(.5)
        ui.click(950, 790)
        issue = shot("planned-issue")
        require(issue, "390x90+930+750", "Colour", "Unsourced claim")
        ui.click(1050, 505); type_text("z")
        before = book.read_bytes()
        click("Save reviewed script", "planned-wrong-before-save")
        time.sleep(1.5)
        wrong = shot("planned-wrong-refused")
        assert "quote is not in the saved source" in " ".join(crop_text(wrong, "390x700+930+120").split()), wrong
        assert book.read_bytes() == before
        ui.click(1030, 550); ui.key("a", "Control_L")
        type_text("the brand guide specifies exactly two blue accents.")
        shot("planned-correct-entered")
        click("Save reviewed script", "planned-correct-before-save")
        time.sleep(2)
        saved = json.loads(book.read_text())
        assert saved["script"]["beats"][0]["claims"][0]["quote"] == "the brand guide specifies exactly two blue accents."
        click("Final-cut review", "planned-final-cut")
        click("Review marked claim", "planned-review-marked")
        claim = shot("planned-review-form")
        text = " ".join(crop_text(claim, "390x700+930+120").split())
        assert "repeat two accents" in text and "the brand guide specifies exactly two blue accents" in text, text
        assert source.read_bytes() == original
        assert (root / "project-first/facts.md").read_text() == "the brand guide specifies exactly two blue accents.\n"
        assert not server.streams
        print("PASS planned unsourced claim, validation and final-cut review")
        raise SystemExit(0)
    click("Final-cut review", "cut-tab")
    shot("cut-review")
    if a.coverage:
        book, = (root / "qt/workbenches/publisher/example.youtube.publisher").glob("*.authoring.json")
        before = book.read_bytes()
        click("Check coverage", "coverage-before")
        time.sleep(2)
        report = shot("coverage-report")
        require(report, "390x700+930+140", "Audience promise", "Not in captions", "Moved", "Plan", "Cut", "Edit beat")
        click("Edit beat", "coverage-before-edit")
        edited = shot("coverage-edit-beat")
        require(edited, "390x700+930+140", "Colour", "repeat two accents")
        assert book.read_bytes() == before
        assert source.read_bytes() == original
        assert not server.streams
        print("PASS coverage report and first beat navigation without mutation")
        raise SystemExit(0)
    if a.wide:
        book, = (root / "qt/workbenches/publisher/example.youtube.publisher").glob("*.authoring.json")
        before = book.read_bytes()
        require(out / "cut-review.png", "380x380+930+225", "repeat two accents", "single accent")
        def move(x):
            XT.XTestFakeMotionEvent(ui.d, -1, x, 507, 0)
            X.XFlush(ui.d)
            time.sleep(.04)
        move(929)
        XT.XTestFakeButtonEvent(ui.d, 1, 1, 0)
        for x in range(929, 551, -14):
            move(x)
        XT.XTestFakeButtonEvent(ui.d, 1, 0, 0)
        X.XFlush(ui.d)
        wide = shot("wide-review")
        require(wide, "760x625+550+215", "Planned", "In the cut", "repeat two accents", "single accent")
        ui.click(790, 290)
        time.sleep(3)
        frame = shot("wide-colour")
        require(frame, "380x610+930+215", "Frame at range start", "00:24")
        assert book.read_bytes() == before and source.read_bytes() == original
        assert not server.streams
        print("PASS compact and wide script comparison, Colour cue frame, no saved changes")
        raise SystemExit(0)
    click("Check claim", "before-claim")
    shot("claim-open")
    print("Reached claim form", out)
    ui.click(1030, 402); type_text("the brand guide specifies exactly two blue accents.")
    ui.click(1030, 540); type_text("source supports two accents.")
    click("Preview evidence", "claim-filled")
    time.sleep(2)
    preview = shot("evidence-preview")
    require(preview, "370x600+935+200", "facts.md", "two blue accents", "00:24", "00:36", "Source supports two accents")
    if a.advice:
        quote = "the brand guide specifies exactly two blue accents."
        cue = "Colour\nRepeat a single accent."
        reply[0] = json.dumps({"finding": "unsupported", "quote": "incorrect quote", "cue_text": cue})
        click("Preview claim request", "advice-before-request")
        shot("advice-request")
        click("Send for review", "advice-before-send-bad")
        time.sleep(3)
        bad = shot("advice-bad-citation")
        assert "check citations" in crop_text(bad, "390x880+930+0"), bad
        assert not locate("Use as draft finding", bad)
        reply[0] = json.dumps({"finding": "the quote supports two accents", "quote": quote, "cue_text": cue})
        click("Send for review", "advice-before-send-good")
        time.sleep(3)
        XT.XTestFakeMotionEvent(ui.d, -1, 1150, 750, 0)
        for _ in range(5):
            XT.XTestFakeButtonEvent(ui.d, 5, 1, 0)
            XT.XTestFakeButtonEvent(ui.d, 5, 0, 0)
        X.XFlush(ui.d)
        time.sleep(.5)
        click("Use as draft finding", "advice-response")
        time.sleep(1)
        click("Preview evidence", "advice-apply")
        time.sleep(1)
        assert len(posts) == 2, posts
        expected = {"brief": "three design tips", "title": "Colour", "line": "repeat two accents.",
                    "claim": "repeat two accents.", "quote": quote, "cue_text": cue,
                    "start_ms": 24000, "end_ms": 36000}
        for post in posts:
            body = json.dumps(post, ensure_ascii=False)
            assert "source supports two accents" not in body and "facts.md" not in body
            messages = post["messages"]
            parsed = [json.loads(m["content"] if isinstance(m["content"], str) else "".join(p["text"] for p in m["content"] if p.get("type") == "text")) for m in messages if m.get("role") == "user"]
            assert parsed == [expected], parsed
        (out / "requests.json").write_text(json.dumps(posts, indent=2))
    click("Use in review", "before-use")
    review = shot("claim-selected")
    print("Claim selected", review)
    ui.click(949, 671)
    ui.click(1050, 717); type_text("two accents planned")
    ui.click(1050, 764); type_text("single accent visible")
    ui.click(949, 790)
    books = list((root / "qt/workbenches/publisher/example.youtube.publisher").glob("*.authoring.json"))
    assert len(books) == 1
    before = books[0].read_bytes()
    fact_path = root / "project-first/facts.md"
    fact_bytes = fact_path.read_bytes()
    fact_path.write_bytes(fact_bytes + b"changed after preview\n")
    click("Approve cut review", "approval-stale")
    time.sleep(2)
    stale = shot("stale-source-refused")
    assert books[0].read_bytes() == before, "Stale review wrote the episode"
    assert "source changed" in crop_text(stale, "380x700+930+120"), stale
    fact_path.write_bytes(fact_bytes)
    XT.XTestFakeMotionEvent(ui.d, -1, 1150, 750, 0)
    for _ in range(4):
        XT.XTestFakeButtonEvent(ui.d, 5, 1, 0)
        XT.XTestFakeButtonEvent(ui.d, 5, 0, 0)
    X.XFlush(ui.d)
    time.sleep(.5)
    click("Approve cut review", "approval-ready")
    time.sleep(2)
    approved = shot("approved")
    require(approved, "380x700+930+120", "Cut review approved")
    books = list((root / "qt/workbenches/publisher/example.youtube.publisher").glob("*.authoring.json"))
    assert len(books) == 1
    saved = json.loads(books[0].read_text())
    review = saved["history"][-1]
    assert review["decision"] == {"intentional_order": True, "visual": "single accent visible", "wording": "two accents planned", "timing": True}
    assert len(review["claims"]) == 1
    claim = review["claims"][0]
    assert claim["beat_id"] == "beat-0" and claim["source"] == "facts.md"
    assert claim["claim"] == "repeat two accents."
    assert claim["quote"] == "the brand guide specifies exactly two blue accents."
    assert claim["finding"] == ("the quote supports two accents" if a.advice else "source supports two accents.")
    assert (claim["first_cue"], claim["last_cue"], claim["start_ms"], claim["end_ms"]) == (2, 2, 24000, 36000)
    assert claim["source_hash"] == hashlib.sha256((root / "project-first/facts.md").read_bytes()).hexdigest()
    assert claim["cue_text"] == "Colour\nRepeat a single accent."
    (out / "saved-review.json").write_text(json.dumps(review, indent=2))
    assert source.read_bytes() == original
    assert (len(posts) == 2 if a.advice else not server.streams)
    project = root / "project-first"
    env = dict(HOME=str(root), PATH=os.environ["PATH"], DISPLAY=display,
               QT_CODING_AGENT_DIR=str(root / "qt"), XDG_RUNTIME_DIR=str(root), WGPU_BACKEND="vulkan")
    os.kill(server.app_pid, signal.SIGTERM)
    time.sleep(1)
    with child([a.binary.resolve(), "--cwd", project, "--no-extensions"], cwd=root, env=env) as reopened:
        ui = Desktop(ui.d, window(display, reopened))
        time.sleep(2)
        restarted = shot("restarted")
        if not locate("Final-cut review", restarted):
            click("Develop", "restart-layout")
            click("Show panel", "restart-panel")
            click("YouTube Publisher", "restart-publisher")
        click("Files", "restart-files")
        ui.click(1030, 266); type_text("cut.mp4")
        ui.click(1030, 314); type_text("cut.srt")
        click("Prepare locally", "restart-prepare")
        time.sleep(4)
        click("Final-cut review", "restart-cut")
        restarted = shot("restart-review")
        require(restarted, "380x700+930+120", "Cut review approved")
        assert json.loads(books[0].read_text())["history"][-1] == review
    print("PASS claim preview, approval, persisted evidence and restart")
