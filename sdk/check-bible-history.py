#!/usr/bin/env python3
"""Exercise Versions on a disposable copy of a managed book in private Xvfb."""
import argparse
import json
from pathlib import Path
import runpy
import shutil
import subprocess as sp
import time

from qt_novelist import install

parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("binary", type=Path)
parser.add_argument("output", type=Path)
parser.add_argument("cli", type=Path)
parser.add_argument("book", type=Path, help="Legacy Coast fixture (read only)")
parser.add_argument("--stale", action="store_true", help="Replace the saved style guide during confirmation")
args = parser.parse_args()
assert not any(path.is_symlink() for path in args.book.rglob("*"))
args.output.mkdir(parents=True, exist_ok=True)
editor = runpy.run_path(str(Path(__file__).with_name("measure-editor.py")))
install(editor, args.cli)
scope = editor["desktop"].__wrapped__.__globals__
fixture = scope["fixture"]


def prepare(root, port, source):
    home = fixture(root, port, source)
    project = root / "project-first"
    (project / "article.md").unlink()
    shutil.copytree(args.book, project, dirs_exist_ok=True, symlinks=True)
    return home


scope["fixture"] = prepare
with editor["desktop"](args.binary.resolve(), 60) as (ui, display, server, root):
    project = root / "project-first"
    notes = Path("story/notes.json")
    origin = (project / notes).read_bytes()
    snapshots = project / ".qt/snapshots"
    alternates = project / ".qt/alternates"
    initial = set(snapshots.iterdir())
    others = set(alternates.iterdir())

    def shot(name):
        time.sleep(.9)
        sp.run(["import", "-display", display, "-window", hex(ui.win),
                args.output / (name + ".png")], check=True)

    def click(x, y):
        ui.click(x, y)
        time.sleep(.35)

    def enter(label):
        for letter in label:
            ui.key(letter)
            time.sleep(.07)

    editor["palette"](ui, "compose")
    click(1211, 66)
    click(1069, 350)
    shot("versions")
    click(1110, 378)
    enter("harbour")
    click(1092, 410)
    shot("saved")
    saved, = set(snapshots.iterdir()) - initial
    assert (saved / notes).read_bytes() == origin
    click(1110, 456)
    enter("cove")
    click(1083, 486)
    shot("alternate")
    alternate, = set(alternates.iterdir()) - others
    assert (alternate / notes).read_bytes() == origin
    pilot = origin.replace(b"skipper", b"pilot")
    captain = origin.replace(b"skipper", b"captain")
    assert len({pilot, captain, origin}) == 3
    (alternate / notes).write_bytes(pilot)
    (project / notes).write_bytes(captain)
    click(1150, 596)
    shot("confirmation")
    text = sp.check_output(["tesseract", args.output / "confirmation.png", "stdout", "--psm", "11"],
                           text=True, stderr=sp.DEVNULL).lower()
    assert "restore" in text and "harbour" in text and "cancel" in text, text
    click(1190, 704)
    shot("cancel")
    assert (project / notes).read_bytes() == captain
    assert set(snapshots.iterdir()) == initial | {saved}
    click(1150, 596)
    shot("second-confirmation")
    if args.stale:
        # Unlike notes, the style guide isn't already covered by the Story Memory checkpoint.
        guide = saved / "style.md"
        original_guide = guide.read_bytes()
        changed = original_guide.replace(b"Style", b"Voice")
        assert changed != original_guide and len(changed) == len(original_guide)
        guide.write_bytes(changed)
        click(1095, 705)
        shot("stale")
        assert set(snapshots.iterdir()) == initial | {saved}
        assert (project / notes).read_bytes() == captain
        assert (alternate / notes).read_bytes() == pilot
        assert (args.book / notes).read_bytes() == origin
        assert (project / "style.md").read_bytes() == original_guide
        sp.run(["convert", args.output / "stale.png", "-crop", "272x60+1018+117",
                "-resize", "300%", args.output / "notice.png"], check=True)
        text = sp.check_output(["tesseract", args.output / "notice.png", "stdout", "--psm", "6"],
                               text=True, stderr=sp.DEVNULL).lower()
        assert "restore failed" in text and "changed" in text, text
        print("PASS refused same-size snapshot edit without touching the active journal or history")
        raise SystemExit(0)
    click(1095, 705)
    shot("restored")
    recovery, = set(snapshots.iterdir()) - initial - {saved}
    assert (recovery / notes).read_bytes() == captain
    assert (project / notes).read_bytes() == origin
    assert (alternate / notes).read_bytes() == pilot
    click(1070, 366)
    click(1070, 630)
    published = project / "published"
    before = set(published.glob("*.md"))
    click(1067, 663)
    shot("export")
    first, = set(published.glob("*.md")) - before
    data = json.loads(origin)
    data["entities"].append({"id": "light", "name": "Harbour Light", "kind": "object"})
    (project / notes).write_text(json.dumps(data))
    click(1067, 674)
    shot("export-with-extra-entity")
    second, = set(published.glob("*.md")) - before - {first}
    assert first.read_bytes() == second.read_bytes()
    assert first.read_bytes() == (args.book / "published/legacy-coast.md").read_bytes()
    assert (args.book / notes).read_bytes() == origin
    assert not server.streams
    print("PASS named restore, cancel, recovery, independent notebook, identical Markdown")
