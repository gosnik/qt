#!/usr/bin/env python3
"""Review a SugarCube inline PNG in a private desktop without a stylesheet."""
import argparse
import csv
import io
import re
import runpy
import struct
import subprocess as sp
import sys
import time
import zlib
from pathlib import Path

from qt_novelist import install

p = argparse.ArgumentParser(description=__doc__)
for name in ("binary", "output", "cli"):
    p.add_argument(name, type=Path)
p.add_argument("--plain", action="store_true", help="Check source drift in an image-free story")
p.add_argument("--inventory", action="store_true", help="Check native inventory play and passage testing")
p.add_argument("--replace", action="store_true", help="Check an ordered replacement inventory on Unlock")
p.add_argument("--reset", action="store_true", help="Check a prefilled inventory emptied on Unlock")
p.add_argument("--init", action="store_true", help="Check tagged initialization in the map and player")
a = p.parse_args()
if sum((a.plain, a.inventory, a.init, a.reset, a.replace)) > 1:
    p.error("Choose one of --plain, --inventory, --replace, --reset or --init")
a.inventory |= a.reset or a.replace
a.output.mkdir(parents=True, exist_ok=True)
editor = runpy.run_path(str(Path(__file__).with_name("measure-editor.py")))
install(editor, a.cli)
scope = editor["desktop"].__wrapped__.__globals__
base = scope["fixture"]
original = Path("crates/qt-novel/tests/fixtures/sugarcube-roundtrip.twee").read_text()
story = original.replace("A lantern shines", "[img[art/lantern.png]]\nA lantern shines").encode()
variant = "replace" if a.replace else "reset" if a.reset else "inventory"
inventory_story = Path(f"crates/qt-novel/tests/fixtures/sugarcube-{variant}.twee").read_bytes()
init_story = Path("crates/qt-novel/tests/fixtures/sugarcube-init.twee").read_bytes()


def png(color=(37, 91, 142)):
    def chunk(kind, data):
        return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data) & 0xffffffff)
    return (b"\x89PNG\r\n\x1a\n" +
            chunk(b"IHDR", struct.pack(">2I5B", 16, 16, 8, 2, 0, 0, 0)) +
            chunk(b"IDAT", zlib.compress((b"\x00" + bytes(color) * 16) * 16)) +
            chunk(b"IEND", b""))


def fixture(root, port, source):
    home = base(root, port, b"# Scratch\n")
    project = root / "project-first"
    if not a.plain and not a.inventory and not a.init:
        (project / "art").mkdir()
        (project / "art/lantern.png").write_bytes(png())
    (project / "lantern.twee").write_bytes(
        init_story if a.init else inventory_story if a.inventory else original.encode() if a.plain else story
    )
    return home


scope["fixture"] = fixture
with editor["desktop"](a.binary.resolve(), 60) as (ui, display, server, root):
    project = root / "project-first"

    def shot(label):
        time.sleep(.8)
        image = a.output / (label + ".png")
        sp.run(["import", "-display", display, "-window", hex(ui.win), image], check=True)
        raw = sp.check_output(["tesseract", image, "stdout", "--psm", "11"], text=True, stderr=sp.DEVNULL)
        (a.output / (label + ".txt")).write_text(raw)
        return " ".join(raw.lower().split())

    def press(label, phrase):
        shot(label)
        image = a.output / (label + ".png")
        tsv = sp.check_output(["tesseract", image, "stdout", "--psm", "11", "tsv"], text=True, stderr=sp.DEVNULL)
        words = [r for r in csv.DictReader(io.StringIO(tsv), delimiter="\t")
                 if r["text"].strip() and 260 < int(r["left"]) < 1100]
        norm = lambda s: "".join(c for c in s.lower() if c.isalnum())
        tokens = [norm(s) for s in phrase.split()]
        for i in range(len(words) - len(tokens) + 1):
            if [norm(r["text"]) for r in words[i:i + len(tokens)]] == tokens:
                r = words[i]
                ui.click(int(r["left"]) + int(r["width"]) // 2, int(r["top"]) + int(r["height"]) // 2)
                return
        raise AssertionError(f"Missing {phrase!r} in {label}")

    editor["palette"](ui, "article")
    editor["palette"](ui, "compose")
    editor["palette"](ui, "sugarcube")
    result = shot("chooser")
    assert "lantern.twee" in result, result
    press("open-story", "open lantern.twee")
    result = shot("opened")
    assert "the lantern gate" in result and "sugarcube 2.37.3" in result and "playable html" in result, result
    def external_write(path, data):
        # A separate process changes only the disposable fixture.
        sp.run([sys.executable, "-c",
                "import pathlib,sys; pathlib.Path(sys.argv[1]).write_bytes(bytes.fromhex(sys.argv[2]))",
                path, data.hex()], check=True)

    if a.init:
        assert "the lantern gate" in result and "sugarcube 2.37.3" in result, result
        ui.click(433, 159)  # Passage map beside Passage source.
        mapped = shot("init-map-open")
        assert "keys" in mapped and "quay" in mapped, mapped
        map_tsv = sp.check_output(["tesseract", a.output / "init-map-open.png", "stdout", "--psm", "11", "tsv"],
                                  text=True, stderr=sp.DEVNULL)
        map_words = list(csv.DictReader(io.StringIO(map_tsv), delimiter="\t"))
        assert not any(r["text"].lower() == "keys" and 244 < int(r["top"]) < 435
                       and 270 < int(r["left"]) < 1000 for r in map_words), "Keys appeared as a playable node"
        ui.click(290, 191)  # Keys is in the source list, outside the playable map.
        selected = shot("keys-selected")
        assert "edit passage" in selected and "starting values" in selected, selected
        assert "test from here" not in selected and "add choice" not in selected, selected
        press("edit-keys", "Edit passage")
        source = shot("keys-source")
        assert "set $key to false" in source, source
        ui.click(325, 220)  # Edit story state in the Keys source.
        state = shot("keys-state")
        assert "story state" in state and "keys" in state and "false" in state, state
        press("back-source", "Cancel")
        shot("keys-returned")
        ui.click(509, 159)
        playing = shot("init-play")
        assert "private playtest" in playing and "search the wreck" in playing, playing
        press("init-full-text", "variables")
        details = shot("init-values")
        assert re.search(r'key\s*=\s*false', details), details
        assert re.search(r'coins\s*=?\s*0\b', details), details
        assert (project / "lantern.twee").read_bytes() == init_story
        assert not (project / "novel.json").exists() and not server.streams
        print("PASS: tagged initialization is author-only and applied before play")
        sys.exit(0)

    if a.inventory:
        assert "the lantern gate" in result and "sugarcube 2.37.3" in result, result
        ui.click(509, 159)
        for _ in range(6):
            playing = shot("inventory-play")
            if "search the wreck" in playing:
                break
        assert "private playtest" in playing and "search the wreck" in playing, playing
        press("search-wreck", "Search the wreck")
        gate = shot("inventory-gate")
        assert "brass key weighs down your pocket" in gate and "unlock" not in gate, gate
        press("full-text", "variables")
        details = shot("inventory-details")
        assert "bag" in details and "key" in details and "coins" in details, details
        if a.reset or a.replace:
            assert "rope" in details and "compass" in details, details
            assert re.search(r"bag count\s*:?\s*3", gate), gate
        else:
            assert re.search(r'bag\s*=\s*\[\s*["“]?key["”]?\s*\]', details), details
        press("circle", "Circle the harbour")
        circled = shot("inventory-circle")
        assert "unlock" in circled and "brass key weighs down your pocket" in circled, circled
        press("unlock", "Unlock")
        opened = shot("inventory-open")
        assert "the key snaps as the gate swings open" in opened, opened
        if a.replace:
            assert re.search(r"bag\s*=.*token.*map", opened), opened
        else:
            assert re.search(r"bag\s*=\s*\[\s*\]", opened), opened
        shot("before-back")
        ui.click(291, 269)  # Player Back, distinct from Back to passage.
        back = shot("inventory-back")
        assert "brass key weighs down your pocket" in back, back
        if a.reset or a.replace:
            assert re.search(r"bag count\s*:?\s*" + ("2" if a.replace else "[0o]"), opened), opened
            assert re.search(r"bag count\s*:?\s*3", back), back
            for view, name in ((gate, "gate"), (opened, "open"), (back, "gate")):
                assert re.search(r"play\s*/\s*" + name, view), view
            press("return-editor", "Back to passage")
            editing = shot("source-restored")
            assert "passage source" in editing and "gate / quay" in editing, editing
            assert "play / gate" not in editing, editing
            assert (project / "lantern.twee").read_bytes() == inventory_story
            assert not (project / "novel.json").exists() and not server.streams
            print(f"PASS: Gate 3, Open {2 if a.replace else 0}, Back 3, source unchanged")
            sys.exit(0)
        press("back-to-passage", "Back to passage")
        press("passage-map", "Passage map")
        mapped = shot("inventory-map")
        assert "gate" in mapped, mapped
        # Choose Gate on the map, then configure a fresh test without replaying choices.
        ui.click(633, 339)  # Gate node in the fixture's map, not the story title.
        selected = shot("gate-selected")
        assert "edit passage gate" in selected and "3 choices" in selected, selected
        press("test-controls", "Test from here")
        controls = shot("inventory-test-controls")
        assert "inventory" in controls and "key" in controls and "coins" in controls, controls
        image = a.output / "inventory-test-controls.png"
        tsv = sp.check_output(["tesseract", image, "stdout", "--psm", "11", "tsv"],
                              text=True, stderr=sp.DEVNULL)
        rows = list(csv.DictReader(io.StringIO(tsv), delimiter="\t"))
        key_labels = [r for r in rows if r["text"].lower() == "key"
                      and 260 < int(r["left"]) < 920 and int(r["top"]) > 650]
        assert len(key_labels) == 1, key_labels
        key = key_labels[0]
        ui.click(int(key["left"]) - 18, int(key["top"]) + int(key["height"]) // 2)
        coin_labels = [r for r in rows if "coins" in r["text"].lower()
                       and 260 < int(r["left"]) < 920 and int(r["top"]) > 650]
        assert len(coin_labels) == 1, coin_labels
        coin = coin_labels[0]
        x, y = int(coin["left"]) + int(coin["width"]) + 25, int(coin["top"]) + int(coin["height"]) // 2
        ui.click(x, y)
        ui.click(x, y)
        ui.key("a", "Control_L")
        ui.key("2")
        ui.key("Return")
        shot("test-coins-selected")
        press("start-test", "Start test")
        tested = shot("inventory-tested")
        assert "brass key weighs down your pocket" in tested and "unlock" in tested, tested
        assert re.search(r'bag\s*=\s*\[\s*["“]?key["”’]?\s*\]', tested), tested
        assert re.search(r'coins\s*=\s*2\b', tested), tested
        assert (project / "lantern.twee").read_bytes() == inventory_story
        assert not (project / "novel.json").exists() and not server.streams
        print("PASS: native inventory play, Back, and configured Gate test")
        sys.exit(0)

    if not a.plain:
        assert "review theme in playable html first" in result, result
        press("text-preview", "Text preview")
        native = shot("text-start")
        assert "text preview skips images" in native and "search the wreck" in native, native
        assert "art/lantern.png" not in native and "private playtest" not in native, native
        press("text-link", "Search the wreck")
        gate = shot("text-gate")
        assert "brass key" in gate and "text preview skips images" in gate, gate
        press("edit-again", "Edit source")
        press("playable", "playable html")
        press("review", "review theme")
        result = shot("reviewed")
        assert "reviewed theme and images" in result and "art/lantern.png" in result, result
        histogram = sp.check_output(
            ["convert", a.output / "reviewed.png", "-format", "%c", "histogram:info:-"],
            text=True,
        )
        assert any("srgb(37,91,142)" in line and int(line.split(":")[0]) >= 1000
                   for line in histogram.splitlines()), "Reviewed thumbnail was not visible"
    else:
        assert "review theme in playable html first" not in result, result

    # The top toolbar's Play opens the isolated target runtime. The lower
    # Text preview button opens the separate native simulation.
    shot("play")
    ui.click(509, 159)
    deadline = time.monotonic() + 25
    while True:
        playing = shot("playing")
        if "private playtest" in playing and "search the wreck" in playing:
            break
        if time.monotonic() >= deadline:
            raise AssertionError("Target player did not become ready: " + playing)
    if a.plain:
        source = project / "lantern.twee"
        external_write(source, original.replace("A lantern shines", "A lantern flickers").encode())
        assert source.read_bytes() != original.encode()
    else:
        asset = project / "art/lantern.png"
        external_write(asset, png((100, 40, 10)))
        assert asset.read_bytes() != png()
    deadline = time.monotonic() + 20
    while time.monotonic() < deadline:
        status = shot("drift-refused")
        if "player stopped" in status:
            break
    else:
        raise AssertionError("Player did not visibly stop after external change: " + status)
    expected = "story changed" if a.plain else "story assets changed"
    assert expected in status, status
    if a.plain:
        assert not (project / "art/lantern.png").exists()
        assert source.read_bytes() == original.replace("A lantern shines", "A lantern flickers").encode()
    else:
        assert (project / "lantern.twee").read_bytes() == story
        assert asset.read_bytes() == png((100, 40, 10))
    assert not (project / "novel.json").exists() and not server.streams
    print("PASS: author Play stopped after external", "source" if a.plain else "PNG", "drift")
