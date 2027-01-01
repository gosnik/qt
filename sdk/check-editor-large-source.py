"""Exercise syntax across distant pages of a large existing Rust source on private Xvfb."""
import argparse
import hashlib
import json
import math
from pathlib import Path
import re
import runpy
import subprocess
import time

from qt_xvfb import X, XT

editor = runpy.run_path(str(Path(__file__).with_name("measure-editor.py")))
parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("binary", type=Path)
parser.add_argument("output", type=Path, nargs="?")
modes = parser.add_mutually_exclusive_group()
modes.add_argument("--no-pages", action="store_true", help="Probe viewport with syntax pages disabled")
parser.add_argument("--memory", action="store_true", help="Sample RSS after equal minimum stage waits")
modes.add_argument("--control", action="store_true", help="Run the ordinary uncoloured editor")
parser.add_argument("--trips", type=int, default=0, help="Measure repeated End/Home pairs after edit and undo")
parser.add_argument("--selection", action="store_true", help="After timing, wheel and replace a document-wide selection")
args = parser.parse_args()
if args.trips < 0:
    parser.error("--trips must be non-negative")
binary = args.binary.resolve(strict=True)
plain = args.control or args.no_pages
mode = "ordinary" if args.control else "viewport" if args.no_pages else "paged"
source = ("pub fn start() -> u32 { 42 }\n" +
          "".join(f"// {i:05} nautical chart — " + "west " * 17 + "\n" for i in range(9800)) +
          "pub fn finish() -> u32 { 73 }").encode()
assert 1024 * 1024 < len(source) < 1280 * 1024


def wait_for(check, what):
    start = time.monotonic()
    while not check():
        if time.monotonic() - start > 12:
            raise RuntimeError(f"Timed out waiting for {what}")
        time.sleep(0.05)
    return round((time.monotonic() - start) * 1000)


with editor["desktop"](binary, 60, viewport=not args.control, large_source=source, no_pages=args.no_pages) as (ui, display, server, root):
    path = root / "project-first/Beacon.rs"
    log = root / "qt.log"

    samples = {}

    def sample(stage, start=None, minimum=0):
        if not args.memory and not args.trips:
            return
        if start is not None:
            time.sleep(max(0, minimum - (time.monotonic() - start)))
        status = Path(f"/proc/{server.app_pid}/status").read_text()
        samples[stage] = {key: int(value) for key, value in
                          re.findall(r"^(VmRSS|VmHWM|RssAnon|RssFile):\s+(\d+) kB", status, re.M)}
        assert len(samples[stage]) == 4

    def capture(stage):
        if args.output:
            output = args.output
            output.mkdir(exist_ok=True, parents=True)
            subprocess.run(["import", "-display", display, "-window", hex(ui.win),
                            output / f"{stage}.png"], check=True)

    def pages():
        return [(int(page), int(count)) for page, count in
                re.findall(r"qt syntax page (\d+) spans (\d+)", log.read_text())]

    def parses():
        return len(re.findall(r"qt syntax page \d+ cached false", log.read_text()))

    def painted(page, y):
        results = pages()
        if not results or results[-1][0] != page or not results[-1][1]:
            return False
        # The private 1320x880 Xvfb display returns BGRX. Require both the
        # keyword and numeric literal in the visible function declaration.
        pixels = ui.pixels(298, y, 255, 50)
        return bytes([247, 173, 223]) in pixels and bytes([149, 185, 255]) in pixels

    def wait_for_paint(start, page, y):
        if plain:
            # The ordinary editor has no syntax signals at this size.
            time.sleep(2)
            return None
        try:
            wait_for(lambda: painted(page, y), f"coloured declaration on page {page}")
        except RuntimeError:
            capture("timeout")
            if args.output:
                (args.output / "timeout.log").write_text(log.read_text())
            raise
        return round((time.monotonic() - start) * 1000)

    sample("startup")
    start = time.monotonic()
    editor["palette"](ui, "beacon", settle=0)
    open_ms = wait_for_paint(start, 0, 200)
    sample("opened", start, 3)
    ui.key("2", "Control_L")
    time.sleep(0.3)
    ui.key("Home", "Control_L")
    capture("first")
    start = time.monotonic()
    ui.key("End", "Control_L")
    end_ms = wait_for_paint(start, 17, 800)
    sample("end", start, 2.1)
    capture("last")
    # Match whole ink strips inside each declaration, excluding the blinking
    # caret at either end. A page log by itself cannot prove visible paint.
    def declaration(key):
        return ui.pixels(320, 812 if key == "End" else 217, 170, 16)

    last = declaration("End")
    if not plain:
        assert re.search(r"qt syntax page 17 cached true", log.read_text())
        assert parses() == 1
    assert path.read_bytes() == source
    for key, modifiers, expected in [("space", (), source + b" "), ("z", ("Control_L",), source)]:
        start = time.monotonic()
        before = len(pages())
        ui.key(key, *modifiers)
        if plain:
            time.sleep(1.5)
        else:
            wait_for(lambda: len(pages()) > before and painted(17, 800), "updated styles")
        sample("edited" if key == "space" else "undone", start, 1.6)
        ui.key("s", "Control_L")
        wait_for(lambda: path.read_bytes() == expected, "saved bytes")
    start = time.monotonic()
    ui.key("Home", "Control_L")
    home_ms = wait_for_paint(start, 0, 200)
    sample("home", start, 2.1)
    trips = {}
    if args.trips:
        first = declaration("Home")
        assert first != last and len(set(first)) > 8 and len(set(last)) > 8
        assert declaration("End") != last
        for index in range(args.trips):
            for key, expected, other, opposite in [
                ("End", last, "Home", first), ("Home", first, "End", last)
            ]:
                assert declaration(other) == opposite and declaration(key) != expected
                before = len(pages())
                start = ui.key(key, "Control_L")
                while declaration(key) != expected:
                    if time.monotonic() - start > 8:
                        capture(f"trip-{index}-{key}")
                        raise RuntimeError(f"Missing {key} paint on trip {index}")
                    time.sleep(0.002)
                elapsed = round((time.monotonic() - start) * 1000, 2)
                trips.setdefault(key, []).append(elapsed)
                time.sleep(0.15)
                assert declaration(key) == expected and declaration(other) != opposite
                if not plain:
                    # Smooth scrolling can request intervening pages as well.
                    updates = pages()[before:]
                    assert updates and updates[-1][0] == (17 if key == "End" else 0) and updates[-1][1], updates
                sample(f"{index + 1}-{key}")
        assert path.read_bytes() == source
    status = Path(f"/proc/{server.app_pid}/status").read_text()
    peak = int(re.search(r"VmHWM:\s+(\d+)", status)[1])
    trace = log.read_text()
    edits = [int(t) / 1000 for t in re.findall(r"qt editor widget (\d+) us", trace)]
    assert len(edits) == 2 and parses() == (0 if plain else 3)
    if plain:
        assert "qt syntax page" not in trace and "qt syntax parse requested" not in trace
    if args.memory or args.no_pages or args.trips:
        actual = set(re.findall(r"qt large source viewport (\w+) paged (\w+)", trace))
        assert actual == {(str(not args.control).lower(), str(not plain).lower())}, actual
    p95 = {key: sorted(times)[math.ceil(len(times) * 0.95) - 1] for key, times in trips.items()}
    # Keep destructive edits to the disposable fixture outside timing and
    # memory samples. Check disk at both states to distinguish a no-op undo.
    result = dict(mode=mode, trips_ms=trips, p95_ms=p95, rss_kib=samples, bytes=len(source),
                  sha256=hashlib.sha256(source).hexdigest(),
                  palette_to_colour_ms=open_ms, end_to_colour_ms=end_ms,
                  home_to_colour_ms=home_ms, edit_undo_widget_ms=edits,
                  process_peak_rss_kib=peak, parses=parses(), pages=pages())
    if args.selection:
        first = declaration("Home")
        XT.XTestFakeMotionEvent(ui.d, -1, 455, 365, 0)
        X.XFlush(ui.d)
        time.sleep(0.15)
        for button in [5, 4]:
            for _ in range(4):
                for down in [1, 0]:
                    XT.XTestFakeButtonEvent(ui.d, button, down, 0)
                X.XFlush(ui.d)
                time.sleep(0.1)
            wait_for(lambda: (declaration("Home") == first) == (button == 4), "wheel motion")
            time.sleep(0.3)
        shift = X.XKeysymToKeycode(ui.d, X.XStringToKeysym(b"Shift_L"))
        XT.XTestFakeKeyEvent(ui.d, shift, 1, 0)
        ui.key("End", "Control_L")
        XT.XTestFakeKeyEvent(ui.d, shift, 0, 0)
        X.XFlush(ui.d)
        time.sleep(1)
        capture("selection")
        for chord, expected in [(("x",), b"x"), (("z", "Control_L"), source)]:
            ui.key(*chord)
            time.sleep(1)
            ui.key("s", "Control_L")
            wait_for(lambda: path.read_bytes() == expected, f"selection save of {len(expected)} bytes")
        result["wheel_and_selection"] = True
    print(json.dumps(result, indent=2))
