"""Open approved example evidence from an isolated Story Memory library."""
import argparse
import csv
import hashlib
import io
import json
from pathlib import Path
import runpy
import subprocess as sp
import time

from qt_novelist import copy, install

parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("binary", type=Path)
parser.add_argument("output", type=Path)
parser.add_argument("cli", type=Path)
parser.add_argument("--stale", action="store_true")
args = parser.parse_args()
args.output.mkdir(parents=True, exist_ok=True)
editor = runpy.run_path(str(Path(__file__).with_name("measure-editor.py")))
install(editor, args.cli)
scope = editor["desktop"].__wrapped__.__globals__
activate = scope["fixture"]
posts = []
quote = "Café lantern"
original = "A wave 🌊. " + quote + " lights the sea.\n"


def fixture(root, port, source):
    home = activate(root, port, source)
    project = root / "project-first"
    book = json.loads(Path("target/redesign/project-first/novel.json").read_text())
    (project / "novel.json").write_text(json.dumps(book))
    (project / "Breakwater.md").write_text(original)
    (project / "Fog.md").write_text("Fog over the harbour.\n")
    start = original.index(quote)
    record = dict(kind="Example", label="Light", text=quote, reveal="scene-001",
                  sources=[dict(scene="scene-001", span=[start, start+len(quote)],
                                digest=hashlib.sha256(original.encode()).hexdigest())])
    library = project / ".qt/novelist/story-memory-library.json"
    library.parent.mkdir(parents=True, exist_ok=True)
    library.write_text(json.dumps(dict(revision=1, entries=[record])))
    return home


scope["fixture"] = fixture
editor["Stream"].do_POST = lambda handler: posts.append(handler.path)
with editor["desktop"](args.binary.resolve(), 60) as (ui, display, _, root):
    project = root / "project-first"
    path = project / "Breakwater.md"
    library = project / ".qt/novelist/story-memory-library.json"
    before = library.read_bytes()

    def shot(name, click=None):
        time.sleep(.85)
        image = args.output / (name+".png")
        sp.run(["import", "-display", display, "-window", hex(ui.win), image], check=True)
        data = sp.check_output(["tesseract", image, "stdout", "--psm", "11", "tsv"],
                               stderr=sp.DEVNULL, text=True)
        words = [r for r in csv.DictReader(io.StringIO(data), delimiter="\t")
                 if r["text"].strip() and int(r["left"]) > 910]
        text = " ".join(r["text"] for r in words).lower()
        if click:
            hit = next((r for r in words if r["text"].lower().strip(".,:·") == click), None)
            assert hit, (click, text)
            ui.click(int(hit["left"])+int(hit["width"])//2, int(hit["top"])+int(hit["height"])//2)
        return text

    editor["palette"](ui, "fog")
    editor["palette"](ui, "compose")
    editor["palette"](ui, [*"story", "space", *"memory"])
    shot("memory", "library")
    shot("load", "load")
    shot("loaded", "source")
    if args.stale:
        path.write_text("Changed ahead. " + original)
    shot("source", "crossing")
    result = shot("opened")
    if args.stale:
        assert "source changed" in result, result
    else:
        selected = copy(ui, display)
        assert selected == quote, repr(selected)
    assert not posts and library.read_bytes() == before
    assert path.read_text() == ("Changed ahead. " if args.stale else "") + original
    print("PASS", "stale source" if args.stale else "Unicode source selection")
