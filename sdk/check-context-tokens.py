#!/usr/bin/env python3
"""Check local tokenizer and conservative estimate in the isolated Story Memory preview."""
import argparse
import csv
import io
import json
from pathlib import Path
import re
import runpy
import subprocess as sp
import time

from qt_novelist import install
from qt_xvfb import X, XT

parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("binary", type=Path)
parser.add_argument("output", type=Path)
parser.add_argument("cli", type=Path)
parser.add_argument("--provider-cap", action="store_true", help="Use the local generation cap without a global override")
args = parser.parse_args()
out = args.output.resolve()
out.mkdir(parents=True, exist_ok=True)
model = Path("models/SmolLM2-135M-Instruct-Q4_K_M.gguf").resolve(strict=True)
editor = runpy.run_path(str(Path(__file__).with_name("measure-editor.py")))
install(editor, args.cli)
scope = editor["desktop"].__wrapped__.__globals__
activate = scope["fixture"]
working = "A ferry crossed the quiet water.\n"
posts = []


def fixture(root, port, source):
    home = activate(root, port, source)
    settings = {
        "defaultProvider": "llama", "defaultModel": "smol", "maxOutputTokens": 256,
        "llama": {
            "selectedModel": "smol",
            "models": [{"id": "smol", "name": "Smol", "path": str(model), "contextWindow": 2048}],
            "backend": {"enabled": True, "gpuLayers": 0},
            "context": {"threads": 4, "batchThreads": 4},
            "generation": {"temperature": 0, "maxOutputTokens": 24},
        },
    }
    if args.provider_cap:
        del settings["maxOutputTokens"]
    (home / "settings.json").write_text(json.dumps(settings))
    project = root / "project-first"
    (project / "novel.json").write_text(json.dumps({
        "project": True, "title": "Crossing", "scenes": [
            {"id": "scene-001", "file": "Breakwater.md", "title": "Breakwater"},
            {"id": "scene-002", "file": "Fog.md", "title": "Fog"},
        ],
    }))
    (project / "Breakwater.md").write_text("The lantern was dark.\n")
    (project / "Fog.md").write_text(working)
    return home


def respond(handler):
    posts.append(handler.path)
    handler.send_error(404)


scope["fixture"] = fixture
editor["Stream"].do_POST = respond
spawn = scope["child"]


def isolated_child(argv, **kwargs):
    return spawn([*argv, "--no-tools"], **kwargs)


scope["child"] = isolated_child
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

    project = root / "project-first"
    protected = [project / name for name in ("novel.json", "Breakwater.md", "Fog.md")]
    original = {p: p.read_bytes() for p in protected}
    # Load the actual local model before asking for a count.
    ui.click(1122, 106)  # Companion → Chat
    time.sleep(.7)
    ui.click(1050, 750)
    for key in "/llama load smol":
        ui.key({"/": "slash", " ": "space"}.get(key, key))
        time.sleep(.04)
    ui.key("Escape")
    ui.key("Return")
    deadline = time.monotonic() + 90
    while time.monotonic() < deadline:
        path = shot("llama-loaded")
        if locate("Loaded llama/smol", path):
            break
        time.sleep(1)
    else:
        raise AssertionError("Could not confirm loaded local model; see llama-loaded.png")
    editor["palette"](ui, "fog")
    editor["palette"](ui, "compose")
    editor["palette"](ui, [*"story", "space", *"memory"])
    click("Preview story context", scroll=True)
    deadline = time.monotonic() + 30
    while time.monotonic() < deadline:
        path = shot("token-preview")
        if locate("Local tokenizer", path) and locate("Estimated", path):
            break
        XT.XTestFakeMotionEvent(ui.d, -1, 1200, 730, 0)
        for _ in range(3):
            XT.XTestFakeButtonEvent(ui.d, 5, 1, 0)
            XT.XTestFakeButtonEvent(ui.d, 5, 0, 0)
            X.XFlush(ui.d)
            time.sleep(.07)
    else:
        raise AssertionError("Local tokenizer or estimate missing; see token-preview.png")
    if args.provider_cap:
        crop = sp.check_output(["convert", path, "-crop", "390x880+930+0", "-resize", "200%", "png:-"])
        words = sp.check_output(["tesseract", "stdin", "stdout", "--psm", "6"], input=crop,
                                stderr=sp.DEVNULL).decode().lower()
        assert re.search(r"\b24\s+reserved\b", words), ("Expected the local provider's 24-token cap", words)
    assert not posts, posts
    assert original == {p: p.read_bytes() for p in protected}
    (out / "observations.json").write_text(json.dumps({
        "model": str(model), "display": "private Xvfb",
        "local_tokenizer": True, "estimate": True, "provider_posts": posts,
        "provider_cap": args.provider_cap,
        "files": "unchanged",
    }, indent=2) + "\n")
print("PASS: loaded local tokenizer and conservative estimate shown without provider calls")
