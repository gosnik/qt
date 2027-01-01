#!/usr/bin/env python3
"""Paired styled Rust editor latency on private Xvfb, using the same binary and documents."""
import argparse
import hashlib
import json
from pathlib import Path
import runpy
import subprocess
import time

from qt_xvfb import X, XT, trace_environment

editor = runpy.run_path(str(Path(__file__).with_name("measure-editor.py")))
scope = editor["desktop"].__wrapped__.__globals__
base_fixture = scope["fixture"]


def fixture(root, port, source):
    home = base_fixture(root, port, source)
    (root / "project-first/Other.rs").write_bytes(OTHER)
    return home


scope["fixture"] = fixture
TAIL = "".join(f"pub fn station_{i:04}() -> u32 {{ {i % 100} }}\n" for i in range(2600)).encode()
SOURCE = b"pub fn alpha() -> u32 { 42 }\n" + TAIL
OTHER = b"pub fn omega() -> u32 { 73 }\n" + TAIL


def digest(data):
    return hashlib.sha256(data).hexdigest()


def wait(check, what, timeout=15):
    start = time.monotonic()
    while not check():
        if time.monotonic() - start > timeout:
            raise RuntimeError(f"Timed out: {what}")
        time.sleep(0.003)


def click(ui, x, y):
    XT.XTestFakeMotionEvent(ui.d, -1, x, y, 0)
    X.XFlush(ui.d)
    time.sleep(0.06)
    start = time.monotonic()
    XT.XTestFakeButtonEvent(ui.d, 1, 1, 0)
    XT.XTestFakeButtonEvent(ui.d, 1, 0, 0)
    X.XFlush(ui.d)
    return start


def wheel(ui, button):
    XT.XTestFakeMotionEvent(ui.d, -1, 530, 400, 0)
    X.XFlush(ui.d)
    time.sleep(0.06)
    start = time.monotonic()
    XT.XTestFakeButtonEvent(ui.d, button, 1, 0)
    XT.XTestFakeButtonEvent(ui.d, button, 0, 0)
    X.XFlush(ui.d)
    return start


def run(binary, probe, count, out):
    result = {"backend": "viewport" if probe else "default", "samples_ms": {}, "source_sha256": digest(SOURCE),
              "other_sha256": digest(OTHER), "failures": []}
    with editor["desktop"](binary, 60, viewport=probe, large_source=SOURCE) as (ui, display, server, root):
        first = root / "project-first/Beacon.rs"
        other = root / "project-first/Other.rs"
        log = root / "qt.log"

        # Fixed ink area excludes the caret and tab bar. The reference images
        # are obtained from the same process after a known action.
        def ink():
            return ui.pixels(320, 221, 320, 15)

        def styled():
            pixels = ui.pixels(298, 221, 255, 15)
            return bytes([247, 173, 223]) in pixels and bytes([149, 185, 255]) in pixels

        def shot(name):
            if out:
                out.mkdir(parents=True, exist_ok=True)
                subprocess.run(["import", "-display", display, "-window", hex(ui.win),
                                str(out / f"{result['backend']}-{name}.png")], check=True)

        def save(expected, path):
            ui.key("s", "Control_L")
            wait(lambda: path.read_bytes() == expected, "exact saved bytes")

        # The feature-gated branch in files.rs requires this environment
        # variable and an eligible document (8 KiB or larger). The binary
        # contains the probe, and the running process must have the expected
        # environment. This checks the actual child, not just our launch args.
        env = Path(f"/proc/{server.app_pid}/environ").read_bytes().split(b"\0")
        assert (b"QT_EDITOR_VIEWPORT=1" in env) == probe
        assert 8192 <= len(SOURCE) <= 256 * 1024
        result["viewport_environment_verified"] = True
        result["probe_eligible_bytes"] = len(SOURCE)

        def measured(label, start, test):
            try:
                wait(test, label)
            except RuntimeError as err:
                shot("timeout-" + label)
                result["failures"].append(str(err))
                raise
            elapsed = (time.monotonic() - start) * 1000
            result["samples_ms"].setdefault(label, []).append(round(elapsed, 3))

        start = time.monotonic()
        editor["palette"](ui, "beacon", settle=0)
        measured("open_to_styled_ink", start, styled)
        ui.key("Home", "Control_L")
        time.sleep(0.4)
        assert styled(), "source must be visibly syntax highlighted"
        original_ink = ink()
        shot("source")

        # Establish an edited reference and verify the saved bytes, then undo.
        start = ui.key("w")
        wait(lambda: ink() != original_ink, "edited ink")
        time.sleep(1.5)
        edited_ink = ink()
        assert edited_ink != original_ink
        save(b"w" + SOURCE, first)
        ui.key("z", "Control_L")
        wait(lambda: ink() == original_ink, "undo ink")
        save(SOURCE, first)
        ui.key("Home", "Control_L")
        time.sleep(0.4)
        for _ in range(count):
            start = ui.key("w")
            measured("type", start, lambda: ink() == edited_ink)
            start = ui.key("BackSpace")
            measured("erase", start, lambda: ink() == original_ink)
        save(SOURCE, first)

        # Wheel down/up once; wait for settled ink before recording references.
        start = wheel(ui, 5)
        wait(lambda: ink() != original_ink, "scroll down")
        time.sleep(0.5)
        down_ink = ink()
        start = wheel(ui, 4)
        wait(lambda: ink() == original_ink, "scroll back")
        time.sleep(0.4)
        assert down_ink != original_ink
        for _ in range(count):
            start = wheel(ui, 5)
            measured("scroll_down", start, lambda: ink() == down_ink)
            time.sleep(0.25)
            start = wheel(ui, 4)
            measured("scroll_up", start, lambda: ink() == original_ink)
            time.sleep(0.25)
        ui.key("Home", "Control_L")
        time.sleep(0.4)

        editor["palette"](ui, "other", settle=0.7)
        ui.key("Home", "Control_L")
        time.sleep(0.4)
        assert styled()
        other_ink = ink()
        assert other_ink != original_ink
        shot("other")
        # Tab positions are recorded in the screenshot. Open Beacon with its
        # tab, then alternate the two existing tabs without a palette search.
        beacon_tab, other_tab = (330, 105), (398, 105)
        click(ui, *beacon_tab)
        wait(lambda: ink() == original_ink, "Beacon tab")
        for _ in range(count):
            start = click(ui, *other_tab)
            measured("switch_to_other", start, lambda: ink() == other_ink)
            time.sleep(0.25)
            start = click(ui, *beacon_tab)
            measured("switch_to_beacon", start, lambda: ink() == original_ink)
            time.sleep(0.25)
        assert first.read_bytes() == SOURCE and other.read_bytes() == OTHER
        result["exact_disk_bytes"] = True
        result["syntax_colors_observed"] = True
        result["trace_widget_samples"] = log.read_text().count("qt editor widget ")
        assert result["trace_widget_samples"] > 0, "missing feature-gated widget trace"
    return result


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--rounds", type=int, default=2, help="Alternating paired process launches")
    parser.add_argument("--count", type=int, default=10, help="Warm repetitions per process")
    args = parser.parse_args()
    if args.rounds < 1 or args.count < 1:
        parser.error("rounds and count must be positive")
    binary = args.binary.resolve(strict=True)
    if b"QT_EDITOR_VIEWPORT" not in binary.read_bytes():
        parser.error("build qt-app with --features editor-load-probe")
    args.output.mkdir(parents=True, exist_ok=True)
    report = {"environment": trace_environment(binary), "protocol": {
        "clock": "time.monotonic; before XTest input to first matching sampled window pixels",
        "open": "includes palette shortcut, query typing, fixed waits and commit",
        "sampling": "3 ms polling plus XGetImage time; rendering/compositor and capture overhead included",
        "display": "private Xvfb 60 Hz, Vulkan; same binary and exact styled Rust source",
        "scope": "warm typing/erase, wheel down/up and existing same-project tab switches; disk checks outside timing",
    }, "runs": []}
    for index in range(args.rounds):
        for probe in ([False, True] if index % 2 == 0 else [True, False]):
            report["runs"].append(run(binary, probe, args.count, args.output))
            (args.output / "samples.json").write_text(json.dumps(report, indent=2) + "\n")
    print(args.output / "samples.json")


if __name__ == "__main__":
    main()
