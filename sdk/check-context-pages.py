#!/usr/bin/env python3
"""Exercise paged local Story Memory search and its separately reviewed loopback send."""
import argparse
import csv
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
args = parser.parse_args()
out = args.output.resolve()
out.mkdir(parents=True, exist_ok=True)
model = Path("models/bge-small-en-v1.5-q8_0.gguf").resolve(strict=True)
editor = runpy.run_path(str(Path(__file__).with_name("measure-editor.py")))
install(editor, args.cli)
scope = editor["desktop"].__wrapped__.__globals__
activate = scope["fixture"]
first_page = "".join(f"FIRST-PAGE-{i:03} crosses the water.\n" for i in range(128))
gull = "Café: a lone gull."
earlier = first_page + gull + "\n"
working = "A ferry crossed the quiet water.\n"
posts = []


def fixture(root, port, source):
    home = activate(root, port, source)
    settings_file = home / "settings.json"
    settings = json.loads(settings_file.read_text())
    settings["memory"] = {"retrieval": {"denseEnabled": True, "embeddingModel": "bge"}}
    settings["llama"] = {
        "models": [{"id": "bge", "name": "bge", "path": str(model), "supportsEmbeddings": True}],
        "embeddings": {"enabled": True, "pooling": "cls"},
    }
    settings_file.write_text(json.dumps(settings))
    project = root / "project-first"
    (project / "novel.json").write_text(json.dumps({
        "project": True, "title": "Crossing", "scenes": [
            {"id": "scene-001", "file": "Breakwater.md", "title": "Breakwater"},
            {"id": "scene-002", "file": "Fog.md", "title": "Fog"},
        ],
    }))
    (project / "Breakwater.md").write_text(earlier)
    (project / "Fog.md").write_text(working)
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
        for i in range(len(words)):
            for n in range(1, min(6, len(words) - i) + 1):
                part = words[i:i+n]
                if max(int(r["top"]) for r in part) - min(int(r["top"]) for r in part) > 35:
                    continue
                if norm(label) == norm(" ".join(r["text"] for r in part)):
                    x = min(int(r["left"]) for r in part)
                    y = min(int(r["top"]) for r in part)
                    right = max(int(r["left"]) + int(r["width"]) for r in part)
                    bottom = max(int(r["top"]) + int(r["height"]) for r in part)
                    return 930 + (x + right) // 4, (y + bottom) // 4
        if label in ("Next page", "Previous page"):
            # The sparse-text OCR often omits outlined buttons. Locate the
            # neighboring page label, then read the button in isolation.
            page = locate("Source page 1" if label == "Next page" else "Source page 2", path)
            if page:
                x, y = 1127, max(0, page[1] - 9)
                crop = sp.check_output(["convert", path, "-crop", f"105x17+{x}+{y}",
                                        "-resize", "500%", "-colorspace", "gray",
                                        "-negate", "-threshold", "65%", "-bordercolor", "white",
                                        "-border", "15", "png:-"])
                text = sp.check_output(["tesseract", "stdin", "stdout", "--psm", "7"],
                                       input=crop, stderr=sp.DEVNULL).decode()
                if norm(label) in norm(text):
                    return x + 45, page[1]
        return None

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


    project = root / "project-first"
    protected = [project / name for name in ("novel.json", "Breakwater.md", "Fog.md")]
    original = {p: p.read_bytes() for p in protected}

    def assert_view(label, *controls):
        path = shot(label)
        for control in controls:
            assert locate(control, path), (label, control, path)
        assert not posts, posts
        return path

    editor["palette"](ui, "fog")
    editor["palette"](ui, "compose")
    editor["palette"](ui, [*"story", "space", *"memory"])
    click("Search earlier passages", scroll=True)
    for key in "bird":
        ui.key(key)
        time.sleep(.07)
    click("Semantic search", scroll=True)
    click("Review search sources", scroll=True)
    assert_view("page-one", "Source page 1", "Next page", "128 earlier passages")
    click("Next page", scroll=True)
    assert_view("page-two", "Source page 2", "Previous page", "1 earlier passage")
    click("Previous page", scroll=True)
    assert_view("page-one-returned", "Source page 1", "Next page", "128 earlier passages")
    click("Next page", scroll=True)
    assert_view("page-two-returned", "Source page 2", "Previous page", "1 earlier passage")
    click("Approve local search", scroll=True)
    # Loading the local model may take longer than a normal UI update.
    deadline = time.monotonic() + 180
    while time.monotonic() < deadline:
        path = shot("search-results")
        if locate("Choose related passages", path):
            break
        assert not posts, posts
        time.sleep(1)
    else:
        raise AssertionError("Local search did not return results")
    click("gull", scroll=True)
    click("Preview selected passages", scroll=True)
    click("Send reviewed context", scroll=True)
    deadline = time.monotonic() + 15
    while not posts and time.monotonic() < deadline:
        time.sleep(.1)
    assert len(posts) == 1, posts
    body = json.dumps(posts[0], ensure_ascii=False)
    assert body.count(gull) == 1 and working.strip() in body, body
    assert "FIRST-PAGE-" not in body and "bird" not in body, body
    assert "tools" not in posts[0] and len(posts[0]["messages"]) == 2, posts
    assert original == {p: p.read_bytes() for p in protected}
    (out / "requests.json").write_text(json.dumps(posts, indent=2, ensure_ascii=False))
print("PASS: paged local search, selected gull only, one reviewed loopback request")
