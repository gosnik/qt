#!/usr/bin/env python3
"""Private Xvfb gate for a local Markdown illustration preview."""
import argparse
from pathlib import Path
import runpy
import struct
import subprocess as sp
import time
import zlib

from qt_novelist import copy, install

p = argparse.ArgumentParser(description=__doc__)
p.add_argument("binary", type=Path)
p.add_argument("output", type=Path)
p.add_argument("cli", type=Path)
p.add_argument("--calibrate", action="store_true")
p.add_argument("--jpeg", action="store_true", help="Check EXIF-rotated local JPEG")
p.add_argument("--inline", action="store_true", help="Check the in-page illustration and text hit geometry")
p.add_argument("--wrapped", action="store_true", help="Check a wrapped illustration description")
p.add_argument("--named-asset", action="store_true", help="Use a spaced asset path in Markdown angle delimiters")
args = p.parse_args()
if args.wrapped and not args.inline:
    p.error("--wrapped requires --inline")
args.output.mkdir(parents=True, exist_ok=True)
editor = runpy.run_path(str(Path(__file__).with_name("measure-editor.py")))
install(editor, args.cli)

def png():
    def chunk(tag, data):
        return struct.pack(">I", len(data)) + tag + data + struct.pack(">I", zlib.crc32(tag + data))
    return (b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", 64, 32, 8, 2, 0, 0, 0))
            + chunk(b"IDAT", zlib.compress((b"\0" + b"\x22\x88\xcc" * 64) * 32))
            + chunk(b"IEND", b""))

def image_bytes():
    if not args.jpeg:
        return png()
    jpeg = sp.check_output(["convert", "png:-", "-quality", "95", "jpeg:-"], input=png())
    # EXIF TIFF IFD0 contains Orientation=6 (90 degrees clockwise).
    exif = (b"Exif\0\0II" + struct.pack("<HIH", 42, 8, 1)
            + struct.pack("<HHI", 0x112, 3, 1) + struct.pack("<H", 6)
            + b"\0\0" + struct.pack("<I", 0))
    return jpeg[:2] + b"\xff\xe1" + struct.pack(">H", len(exif) + 2) + exif + jpeg[2:]

def image_bounds(ui):
    pixels = ui.pixels(450, 300, 420, 300)
    matches = []
    for i in range(0, len(pixels), 4):
        b, g, r = pixels[i:i + 3]
        if abs(b - 204) < 12 and abs(g - 136) < 12 and abs(r - 34) < 12:
            matches.append(((i // 4) % 420, (i // 4) // 420))
    if not matches:
        return (0, 0, 0)
    return (len(matches), max(x for x, _ in matches) - min(x for x, _ in matches) + 1,
            max(y for _, y in matches) - min(y for _, y in matches) + 1)

def check_pixels(ui):
    count, width, height = image_bounds(ui)
    assert count > 100, "Missing local image pixels"
    assert (width, height) == ((32, 64) if args.jpeg else (64, 32)), (width, height)

with editor["desktop"](args.binary.resolve(), 60) as (ui, display, server, root):
    project = root / "project-first"
    path = project / "article.md"
    asset = "art/pier.jpg" if args.jpeg else "art/pier.png"
    if args.named_asset:
        asset = "art/Harbour lights (draft).jpg" if args.jpeg else "art/Harbour lights (draft).png"
    art = project / asset
    art.parent.mkdir(exist_ok=True)
    art.write_bytes(image_bytes())
    alt = ("Harbour lights shine across the western breakwater while the fishing boats "
           "return through the evening mist. Beyond the pier a narrow path follows "
           "the shore past the old stone warehouse and ends beside the last lantern."
           if args.wrapped else "Harbour lights")
    destination = f"<{asset}>" if args.named_asset else asset
    raw = (f"# Water\n\nBefore the illustration.\n\n![{alt}]({destination})\n\nAfter the illustration.\n"
           if args.inline else f"# Water\n\n![Harbour lights]({destination})\n")
    path.write_bytes(raw.encode())

    def shot(name):
        time.sleep(.8)
        sp.run(["import", "-display", display, "-window", hex(ui.win),
                args.output / (name + ".png")], check=True)

    def key(k, mod=None):
        ui.key(k, mod)
        time.sleep(.2)

    editor["palette"](ui, "article")
    editor["palette"](ui, "compose")
    shot("page")
    import csv
    import io

    def ocr_words(name):
        result = sp.check_output(["tesseract", args.output / (name + ".png"),
                                  "stdout", "--psm", "11", "tsv"], stderr=sp.DEVNULL)
        return [r for r in csv.DictReader(io.StringIO(result.decode()), delimiter="\t")
                if r["text"].strip()]

    def click_label(name, label):
        import re
        rows = ocr_words(name)
        norm = lambda s: re.sub(r"[^a-z0-9]", "", s.lower())
        for i in range(len(rows)):
            for n in range(1, 6):
                part = rows[i:i+n]
                if len(part) != n or norm(" ".join(r["text"] for r in part)) != norm(label):
                    continue
                if max(int(r["top"]) for r in part) - min(int(r["top"]) for r in part) > 24:
                    continue
                x = (min(int(r["left"]) for r in part) +
                     max(int(r["left"])+int(r["width"]) for r in part)) // 2
                y = (min(int(r["top"]) for r in part) +
                     max(int(r["top"])+int(r["height"]) for r in part)) // 2
                ui.click(x, y)
                return
        raise AssertionError(f"Missing {label} in {name}")

    if args.inline:
        def word(name, text):
            matches = [r for r in ocr_words(name) if r["text"].strip(".,:").lower() == text.lower()
                       and 270 < int(r["left"]) < 925]
            assert len(matches) == 1, (name, text, matches)
            r = matches[0]
            return ((int(r["left"]) + int(r["width"]) // 2,
                     int(r["top"]) + int(r["height"]) // 2))

        def select_line(name, marker, expected):
            ui.click(*word(name, marker))
            key("Home")
            key("End", "Shift_L")
            assert copy(ui, display) == expected

        # Selecting the image exposes the existing preview controls.
        alt_pos = word("page", "Harbour")
        ui.click(*alt_pos)
        shot("image-selected")
        key("Return", "Control_L")
        shot("preview")
        # The preview offers a separate Show on page action.
        click_label("preview", "Show on page")
        shot("inline")
        def image_matches():
            # Detect the actual image rectangle in the editor, excluding sidebars.
            pixels = ui.pixels(270, 100, 655, 730)
            matches = []
            for i in range(0, len(pixels), 4):
                b, g, r = pixels[i:i+3]
                if abs(b-204) < 12 and abs(g-136) < 12 and abs(r-34) < 12:
                    matches.append((270+(i//4) % 655, 100+(i//4) // 655))
            return matches

        matches = image_matches()
        assert len(matches) > 100, "No inline image pixels"
        left, right = min(x for x, _ in matches), max(x for x, _ in matches)
        top, bottom = min(y for _, y in matches), max(y for _, y in matches)
        width, height = right-left+1, bottom-top+1
        ratio = width / height
        expected_ratio = .5 if args.jpeg else 2.
        assert abs(ratio-expected_ratio) < .12, (left, top, right, bottom)
        before = word("inline", "Before")
        after = word("inline", "After")
        assert before[1] < top and bottom < after[1], (before, top, bottom, after)
        click_label("inline", "Hide image")
        shot("hidden")
        assert len(image_matches()) < 100, "Image remained visible after hiding"
        assert word("hidden", "Before") == before, "Toolbar moved neighboring text"
        # Reopen the same image and verify the original geometry is restored.
        ui.click(*alt_pos)
        key("Return", "Control_L")
        shot("reopen-preview")
        click_label("reopen-preview", "Show on page")
        shot("inline")
        reopened = image_matches()
        assert len(reopened) > 100
        assert (min(x for x, _ in reopened), min(y for _, y in reopened),
                max(x for x, _ in reopened), max(y for _, y in reopened)) == (
                    left, top, right, bottom), "Image geometry changed on reopening"
        # The preview shortcut toggles the same image while the alt is selected.
        ui.click(*word("inline", "lights"))
        key("Return", "Control_L")
        shot("shortcut-hidden")
        assert len(image_matches()) < 100, "Ctrl Enter did not hide the image"
        assert word("shortcut-hidden", "Before") == before, "Shortcut moved neighboring text"
        ui.click(*alt_pos)
        key("Return", "Control_L")
        shot("shortcut-preview")
        click_label("shortcut-preview", "Show on page")
        shot("inline")
        assert len(image_matches()) > 100, "Image did not reopen after shortcut"
        if args.wrapped:
            first = word("inline", "Harbour")
            last = word("inline", "lantern")
            assert last[1] - first[1] >= 32, ("Description did not wrap", first, last)
            # The displayed snapshot stays visible when the source asset disappears.
            art.unlink()
            shot("asset-removed")
            assert len(image_matches()) > 100, "Pinned image disappeared"
            click_label("asset-removed", "Hide image")
            shot("asset-hidden")
            assert len(image_matches()) < 100
            ui.click(*alt_pos)
            key("Return", "Control_L")
            shot("asset-unavailable")
            unavailable = " ".join(r["text"] for r in ocr_words("asset-unavailable")).lower()
            assert "image unavailable" in unavailable, unavailable
            assert len(image_matches()) < 100
            key("Escape")
            art.write_bytes(image_bytes())
            ui.click(*alt_pos)
            key("Return", "Control_L")
            shot("asset-restored-preview")
            click_label("asset-restored-preview", "Show on page")
            shot("inline")
            assert len(image_matches()) > 100, "Restored asset did not load"
        select_line("inline", "Before", "Before the illustration.")
        select_line("inline", "After", "After the illustration.")
        if args.wrapped:
            ui.click(*word("inline", "Harbour"))
            key("Home")
            for _ in "Harbour":
                key("Right", "Shift_L")
            assert copy(ui, display) == "Harbour"
            for c in "Beacon":
                key(c.lower(), "Shift_L" if c.isupper() else None)
        else:
            select_line("inline", "Harbour", "Harbour lights")
            key("x")
        shot("edited")
        assert len(image_matches()) < 100, "Image remained after editing the document"
        key("s", "Control_L")
        time.sleep(1.5)
        changed = raw.replace("Harbour", "Beacon", 1) if args.wrapped else raw.replace("Harbour lights", "x", 1)
        assert path.read_bytes() == changed.encode(), path.read_text()
        key("z", "Control_L")
        key("s", "Control_L")
        time.sleep(1.5)
        assert path.read_bytes() == raw.encode(), path.read_text()
        assert art.read_bytes() == image_bytes()
        assert not (project / "novel.json").exists() and not server.streams
        print(f"PASS inline illustration {width}x{height}, text hits, alt edit and undo")
        raise SystemExit(0)
    # Select a position within the image's alternative text.
    ui.click(330, 265)
    time.sleep(.4)
    shot("caret")
    key("Return", "Control_L")
    shot("preview")
    if args.calibrate:
        raise SystemExit(0)
    words = sp.check_output(["tesseract", args.output / "preview.png", "stdout", "--psm", "11"],
                            text=True, stderr=sp.DEVNULL).lower()
    assert "harbour lights" in words, words
    # XGetImage returns BGR(A) on the private Xvfb visual.
    check_pixels(ui)
    key("Escape")
    shot("closed")
    click_label("closed", "View image")
    shot("toolbar-preview")
    check_pixels(ui)
    key("Escape")
    # Edit the source through the normal editor and verify exact bytes.
    ui.click(330, 265)
    time.sleep(.4)
    key("Home")
    for _ in range(6 if args.jpeg else 7):
        key("Right")
    if args.jpeg:
        key("Right", "Shift_L")
    key("x")
    key("s", "Control_L")
    time.sleep(1.5)
    changed = raw.replace("Harbour", "Harboux" if args.jpeg else "Harbourx", 1)
    assert path.read_bytes() == changed.encode(), path.read_text()
    key("z", "Control_L")
    key("s", "Control_L")
    time.sleep(1.5)
    assert path.read_bytes() == raw.encode()
    assert art.read_bytes() == image_bytes()
    # The same reference must refuse missing files and symlinks.
    art.unlink()
    click_label("closed", "View image")
    shot("missing")
    assert image_bounds(ui)[0] < 100
    def unavailable(name):
        words = sp.check_output(["tesseract", args.output / (name + ".png"), "stdout",
                                 "--psm", "11"], text=True, stderr=sp.DEVNULL).lower()
        assert "image unavailable" in words, words
    unavailable("missing")
    key("Escape")
    outside = root / "outside.png"
    outside.write_bytes(image_bytes())
    art.symlink_to(outside)
    click_label("closed", "View image")
    shot("symlink")
    assert image_bounds(ui)[0] < 100
    unavailable("symlink")
    key("Escape")
    assert not (project / "novel.json").exists()
    assert not server.streams
    print("PASS local illustration preview, edit and undo")
