#!/usr/bin/env python3
"""Novelist read-only draft gate. Run from the QT root on private Linux X11."""
import argparse
import json
import os
from pathlib import Path
import subprocess as sp
import sys
import tempfile
import time

from qt_xvfb import Desktop, X, XT, child, fingerprint, private_display, window

FIXTURE = Path("crates/qt-novel/tests/fixtures/outline-breakwater.md")
PACKAGE = Path("examples/workbenches/novelist").resolve()


def check(binary, cli, output, scale, backend, switch=False, mixed=False, fault=None, emoji=False, fixture=FIXTURE, emoji_probe=None):
    output.mkdir(parents=True, exist_ok=True)
    original = fixture.read_bytes()
    with tempfile.TemporaryDirectory() as tmp, private_display(60, scale=scale) as (display, d):
        home = Path(tmp)
        root = home / "project-first"
        root.mkdir()
        env = dict(HOME=tmp, PATH=os.environ["PATH"], XDG_RUNTIME_DIR=tmp, DISPLAY=display,
                   QT_CODING_AGENT_DIR=str(home / "agent"), WINIT_X11_SCALE_FACTOR=str(scale),
                   WGPU_BACKEND="vulkan", QT_PREVIEW_TIMINGS="1", QT_PREVIEW_BACKEND=backend)
        if fault:
            assert backend == "vello", "--fault requires --backend vello"
            env["QT_PREVIEW_FAULT"] = fault
        if emoji:
            env["QT_PREVIEW_EMOJI_PROBE"] = emoji_probe or "1"
        second = home / "project-second"
        second.mkdir()
        (second / "Other.md").write_text("# Separate workspace\n")
        agent = home / "agent"
        agent.mkdir()
        (agent / "projects.json").write_text(json.dumps(
            {"projects": [{"path": str(p)} for p in (root, second)]}))
        draft = root / "Breakwater.md"
        draft.write_bytes(original)
        other = root / "Fog.md"
        fog_bytes = "# Fog\n\nCafé Zoë 🙂\n".encode() if mixed else b"# Fog\n"
        other.write_bytes(fog_bytes)
        unsupported = root / "Zfallback.md"
        if mixed:
            unsupported.write_text("# Fallback\n\nUnsupported \U0010ffff\n")

        def workbench(*args):
            return sp.check_output([cli, "workbench", *args], cwd=root, env=env, text=True).strip()

        package = home / "novelist.wspkg"
        pin = workbench("pack", PACKAGE, package)
        workbench("install", package, pin)
        workbench("enable", pin)
        workbench("activate", pin, "graph.story.read", "layout.compose", "manuscript.ui")
        log = output / "app.log"
        records = {}
        with log.open("w") as stderr, child(
            [binary, "--cwd", root, "--no-extensions"], env=env, cwd=root, stderr=stderr
        ) as app:
            win = window(display, app, scale=scale)
            ui = Desktop(d, win)

            def click(x, y):
                ui.click(x * scale, y * scale)
                time.sleep(0.25)


            def capture(label, fallback=False):
                if backend == "vello" and not fallback:
                    # Wake the UI and require a new presentation for this capture.
                    before = sum(line.startswith("qt-vello-present") for line in log.read_text().splitlines())
                    XT.XTestFakeMotionEvent(d, -1, 1100 * scale, 115 * scale, 0)
                    X.XFlush(d)
                time.sleep(1.8 if backend == "vello" and scale == 2 else 0.65)
                sp.run(["import", "-display", display, "-window", hex(win),
                        output / (label + ".png")], check=True)
                lines = [s for s in log.read_text().splitlines() if s.startswith("qt-preview egui ")]
                if not lines:
                    raise RuntimeError(f"Missing preview trace at {label}")
                values = dict(field.split("=", 1) for field in lines[-1].split()[2:])
                if float(values["scale"]) != scale:
                    raise RuntimeError(f"Observed scale differs at {label}: {values}")
                if backend == "vello" and not fallback:
                    trace = log.read_text().splitlines()
                    count = sum(line.startswith("qt-vello-present") for line in trace)
                    if count <= before:
                        raise RuntimeError(f"No new Vello presentation during {label} capture interval")
                    values["vello_present_count"] = count
                    for marker in ("qt-vello ready=true", "qt-vello-submit ok=true"):
                        if not any(line.startswith(marker) for line in trace):
                            raise RuntimeError(f"Missing {marker} at {label}")
                values["physical"] = [round(scale * float(values[k])) for k in ("width", "height")]
                records[label] = values
                print(scale, label, values, flush=True)
                return values

            def chord(k):
                def control(down):
                    code = X.XKeysymToKeycode(d, X.XStringToKeysym(b"Control_L"))
                    XT.XTestFakeKeyEvent(d, code, down, 0)
                    X.XFlush(d)
                    time.sleep(0.12)
                control(1)
                ui.key(k)
                time.sleep(0.23)
                control(0)

            def copy(expected):
                click(1090, 280)
                chord("a")
                chord("c")
                actual = sp.check_output([sys.executable, "-c",
                    "import tkinter as t,sys; r=t.Tk(); r.withdraw(); "
                    "sys.stdout.buffer.write(r.clipboard_get().encode())"], env=env)
                if actual != expected:
                    raise RuntimeError(f"Unexpected clipboard: {len(actual)} bytes at {scale}×; prefix={actual[:50]!r}")

            time.sleep(1.5)
            click(74, 270)
            time.sleep(0.8)
            click(350, 815)
            menu = output / "view-menu.png"
            sp.run(["import", "-display", display, "-window", hex(win), menu], check=True)
            click(400, 788)
            click(830, 105)
            if fault:
                def trace():
                    return log.read_text().splitlines()

                def count(marker):
                    return sum(line.startswith(marker) for line in trace())

                def wait_for(marker, minimum=1):
                    deadline = time.monotonic() + 12
                    while time.monotonic() < deadline:
                        if count(marker) >= minimum:
                            return
                        time.sleep(.1)
                    raise RuntimeError(f"Missing {marker} ({minimum}): {trace()[-12:]}")

                def screenshot(label):
                    sp.run(["import", "-display", display, "-window", hex(win),
                            output / (label + ".png")], check=True)

                wait_for("qt-vello-present")
                screenshot("first-presentation")
                # Wake a new render pass after the first presentation.
                XT.XTestFakeMotionEvent(d, -1, 1100 * scale, 115 * scale, 0)
                X.XFlush(d)
                wait_for("qt-vello-fallback")
                wait_for("qt-vello-release")
                lines = trace()
                first_present = next(i for i, line in enumerate(lines) if line.startswith("qt-vello-present"))
                fallback_index = next(i for i, line in enumerate(lines) if line.startswith("qt-vello-fallback"))
                assert first_present < fallback_index, "Fault preceded the first presentation"
                assert any(line.startswith("qt-vello-release") for line in lines[fallback_index-2:]), "No fault release"
                time.sleep(.7)
                capture("fallback", fallback=True)
                present_after_release = count("qt-vello-present")
                copy(original)
                time.sleep(.7)
                assert count("qt-vello-present") == present_after_release, "Stale GPU presentation"
                assert draft.read_bytes() == original
                # The renderer picker explicitly retries the failed backend.
                submits = count("qt-vello-submit ok=true")
                presents = count("qt-vello-present")
                retries = count("qt-vello-retry")
                click(1070, 146)
                wait_for("qt-vello-retry", retries + 1)
                wait_for("qt-vello-submit ok=true", submits + 1)
                wait_for("qt-vello-present", presents + 1)
                screenshot("retry")
                copy(original)
                ui.key("x")
                time.sleep(.3)
                copy(original)
                assert draft.read_bytes() == original == fixture.read_bytes()
                assert not (root / "novel.json").exists()
                (output / "observations.json").write_text(json.dumps(dict(
                    backend=backend, fault=fault, scale=scale, binary=fingerprint(binary),
                    fixture=fingerprint(fixture), package=pin,
                    fallback=count("qt-vello-fallback"), releases=count("qt-vello-release"),
                    presents=count("qt-vello-present"), copied_bytes=len(original),
                    source_unchanged=True), indent=2) + "\n")
                print(f"PASS {fault}: fallback, release, copy and explicit Vello retry", flush=True)
                return
            top = capture("open")
            if emoji and backend == "vello":
                trace = log.read_text().splitlines()
                expected = ("qt-vello-emoji face=NotoEmoji-Regular count=2 wave=true rocket=true"
                            if emoji_probe != "color" else
                            "qt-vello-color face=NotoColorEmoji count=3 joined=1")
                assert any(line == expected for line in trace), f"Emoji face was not resolved: {expected}"
                assert not any(line.startswith("qt-vello-fallback") for line in trace), "Unexpected emoji fallback"
            if emoji:
                copy(original)
                assert draft.read_bytes() == original == fixture.read_bytes()
                assert not (root / "novel.json").exists()
                (output / "observations.json").write_text(json.dumps(dict(
                    backend=backend, scale=scale, binary=fingerprint(binary),
                    fixture=fingerprint(fixture), copied_bytes=len(original),
                    bundled_face_verified=backend == "vello" and emoji_probe != "color",
                    color_face_verified=backend == "vello" and emoji_probe == "color", source_unchanged=True
                ), indent=2) + "\n")
                return
            for _ in range(8):
                click(1228, 114)
            zoomed = capture("zoom")
            assert float(zoomed["size"]) > float(top["size"])
            XT.XTestFakeMotionEvent(d, -1, 1120 * scale, 450 * scale, 0)
            for _ in range(5):
                for down in (1, 0):
                    XT.XTestFakeButtonEvent(d, 5, down, 0)
                X.XFlush(d)
                time.sleep(0.09)
            scrolled = capture("scroll")
            assert float(scrolled["scroll"]) > float(zoomed["scroll"])
            copy(original)
            capture("selection")
            if switch:
                assert backend == "vello", "--switch requires --backend vello"
                def count_marker(marker):
                    return sum(line.startswith(marker) for line in log.read_text().splitlines())
                releases = count_marker("qt-vello-release")
                click(1270, 114)
                time.sleep(0.5)
                assert count_marker("qt-vello-release") > releases, "Vello target not released"
                click(1090, 167)  # Resume selection after toolbar focus.
                chord("c")
                actual = sp.check_output([sys.executable, "-c",
                    "import tkinter as t,sys; r=t.Tk(); r.withdraw(); "
                    "sys.stdout.buffer.write(r.clipboard_get().encode())"], env=env)
                assert actual == original, "Selection lost during backend switch"
                submits = count_marker("qt-vello-submit ok=true")
                presents = count_marker("qt-vello-present")
                click(1270, 114)
                time.sleep(0.8)
                assert count_marker("qt-vello-submit ok=true") > submits, "No new Vello submit"
                assert count_marker("qt-vello-present") > presents, "No new Vello presentation"
                capture("switched-back")
                copy(original)
            ui.key("x")
            time.sleep(0.3)
            copy(original)
            click(407, 266)
            chord("Home")
            ui.key("x")
            assert capture("unsaved")["dirty"] == "true"
            copy(original.replace(b"# ", b"# x", 1))
            click(77, 302)
            assert capture("second", fallback=mixed)["dirty"] == "false"
            copy(other.read_bytes())
            if mixed:
                assert backend == "vello", "--mixed requires --backend vello"
                fallback_before = sum(line.startswith("qt-vello-fallback") for line in log.read_text().splitlines())
                click(77, 334)
                time.sleep(1)
                fallback_frame = capture("fallback", fallback=True)
                copy(unsupported.read_bytes())
                trace = log.read_text().splitlines()
                assert sum(line.startswith("qt-vello-fallback") for line in trace) > fallback_before, "Missing fallback for unsupported document"
                count = sum(line.startswith("qt-vello-present") for line in trace)
                time.sleep(0.8)
                later = log.read_text().splitlines()
                assert sum(line.startswith("qt-vello-present") for line in later) == count, "Stale Vello presentation"
            click(77, 270)
            assert capture("return")["dirty"] == "true"
            copy(original.replace(b"# ", b"# x", 1))
            click(160, 25)
            menu = output / "project-menu.png"
            sp.run(["import", "-display", display, "-window", hex(win), menu], check=True)
            click(195, 260)
            time.sleep(1.2)
            switched = output / "other-project.png"
            sp.run(["import", "-display", display, "-window", hex(win), switched], check=True)
            words = sp.check_output(["tesseract", switched, "stdout", "--psm", "6"]).decode().lower()
            if "second" not in words or "breakwater" in words:
                raise RuntimeError(f"Check project switch: {words[:160]}")
            ui.key("Left", "Alt_L")
            time.sleep(0.8)
            assert capture("back")["dirty"] == "true"
            copy(original.replace(b"# ", b"# x", 1))
            workbench("revoke", "example.novelist.workbench")
            time.sleep(2.8)
            revoked = output / "revoked.png"
            sp.run(["import", "-display", display, "-window", hex(win), revoked], check=True)
            panel = sp.check_output(["convert", revoked, "-crop",
                                     f"{330*scale}x{650*scale}+{990*scale}+{105*scale}", "png:-"])
            words = sp.check_output(["tesseract", "stdin", "stdout", "--psm", "6"],
                                    input=panel).decode().lower()
            if "reload" not in words or "breakwater" in words:
                raise RuntimeError(f"Check revoked pane: {words[:160]}")
            assert draft.read_bytes() == original == fixture.read_bytes()
            assert other.read_bytes() == fog_bytes and not (root / "novel.json").exists()
            adapter = next(line.removeprefix("qt-preview-adapter ")
                           for line in log.read_text().splitlines()
                           if line.startswith("qt-preview-adapter "))
            result = dict(backend=backend, binary=fingerprint(binary), fixture=fingerprint(fixture),
                          package=pin, hz=60, adapter=adapter, frames=records,
                          copied="full source, unchanged after attempted typing, x + full source, "
                                 "Fog.md, edited source before and after project switch")
            (output / "observations.json").write_text(json.dumps(result, indent=2) + "\n")


def emoji_check(binary, cli, output):
    """Compare two real bundled emoji outlines, with no fallback allowed."""
    from PIL import Image, ImageChops, ImageFilter
    output.mkdir(parents=True, exist_ok=True)
    fixture = output / "emoji-fixture.md"
    original = FIXTURE.read_bytes()
    expected = "# Emoji gate\n\n🌊 🚀\n\n".encode() + original
    try:
        with fixture.open("xb") as out:
            out.write(expected)
    except FileExistsError:
        if fixture.read_bytes() != expected:
            raise ValueError(f"Existing emoji fixture differs: {fixture}")
    for scale in (1, 2):
        for backend in ("egui", "vello"):
            check(binary, cli, output / f"{backend}-{scale}x", scale, backend, emoji=True, fixture=fixture)
        # The isolated reference is in the same column in both runs.
        # Compare visible ink against the egui rendering, allowing AA and
        # small baseline differences. Each emoji must have visible ink.
        masks = []
        for backend in ("egui", "vello"):
            with Image.open(output / f"{backend}-{scale}x/open.png") as image:
                box = tuple(v * scale for v in (1028, 190, 1072, 225))
                masks.append(image.convert("L").crop(box).point(lambda p: 255 if p > 110 else 0))
        a, b = masks
        assert a.size == b.size
        results = []
        for left, right in ((0, 18), (18, 44)):
            box = (left * scale, 0, right * scale, 35 * scale)
            aa, bb = a.crop(box), b.crop(box)
            ink_a = aa.histogram()[255]
            ink_b = bb.histogram()[255]
            assert min(ink_a, ink_b) >= 8 * scale * scale, (scale, left, ink_a, ink_b)
            # Dilate before measuring overlap so the comparison tolerates
            # outline hinting and antialiasing differences.
            expanded_a = aa.filter(ImageFilter.MaxFilter(4 * scale + 1))
            expanded_b = bb.filter(ImageFilter.MaxFilter(4 * scale + 1))
            overlap_a = ImageChops.multiply(aa, expanded_b).histogram()[255] / ink_a
            overlap_b = ImageChops.multiply(bb, expanded_a).histogram()[255] / ink_b
            assert min(overlap_a, overlap_b) >= .70, (scale, left, overlap_a, overlap_b)
            results.append(dict(ink=[ink_a, ink_b], overlap=[overlap_a, overlap_b]))
        (output / f"emoji-{scale}x.json").write_text(json.dumps(results, indent=2) + "\n")
    assert FIXTURE.read_bytes() == original
    print("PASS bundled emoji: visible egui/Vello ink, exact copy and source at 1× and 2×.")


def color_emoji_check(binary, cli, output):
    """Compare a color emoji run and joined sequence at both display scales."""
    from PIL import Image
    output.mkdir(parents=True, exist_ok=True)
    fixture = output / "color-emoji-fixture.md"
    original = FIXTURE.read_bytes()
    expected = "# Emoji gate\n\n🌊 🚀 👩‍🚀\n\n".encode() + original
    try:
        with fixture.open("xb") as out:
            out.write(expected)
    except FileExistsError:
        if fixture.read_bytes() != expected:
            raise ValueError(f"Existing color emoji fixture differs: {fixture}")
    for scale in (1, 2):
        for backend in ("egui", "vello"):
            check(binary, cli, output / f"{backend}-{scale}x", scale, backend,
                  emoji=True, emoji_probe="color", fixture=fixture)
        # The bundled outlines are neutral. A trace alone would miss an empty
        # texture, and white-pixel overlap would penalise a saturated blue wave.
        results = {}
        for backend in ("egui", "vello"):
            with Image.open(output / f"{backend}-{scale}x/open.png") as image:
                rgb = image.convert("RGB")
                results[backend] = []
                for left, right in ((1028, 1046), (1046, 1062), (1062, 1100)):
                    cell = rgb.crop(tuple(v * scale for v in (left, 190, right, 225)))
                    pixels = [cell.getpixel((x, y)) for y in range(cell.height) for x in range(cell.width)]
                    ink = sum(max(p) > 110 for p in pixels)
                    saturated = sum(max(p) - min(p) > 55 for p in pixels)
                    assert ink >= 8 * scale * scale, (backend, scale, left, ink)
                    results[backend].append(dict(ink=ink, saturated=saturated))
                rgb.crop(tuple(v * scale for v in (1018, 172, 1132, 239))).save(
                    output / f"{backend}-color-{scale}x.png")
        for ref, rendered in zip(results["egui"], results["vello"]):
            assert rendered["saturated"] >= ref["saturated"] + 8 * scale * scale, results
        (output / f"color-{scale}x.json").write_text(json.dumps(results, indent=2) + "\n")
    assert FIXTURE.read_bytes() == original
    print("PASS color emoji: three regions, joined sequence, exact copy and source at 1× and 2×.")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("cli", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--scale", type=int, choices=(1, 2))
    parser.add_argument("--backend", choices=("egui", "vello"), default="egui")
    parser.add_argument("--switch", action="store_true")
    parser.add_argument("--mixed", action="store_true")
    parser.add_argument("--fault", choices=("missing", "submit"), help="Exercise one simulated Vello failure and retry")
    parser.add_argument("--emoji", action="store_true", help="Compare bundled monochrome emoji in egui and Vello")
    parser.add_argument("--color-emoji", action="store_true", help="Compare color emoji and joined sequence")
    parser.add_argument("--baseline", type=Path, help="Directory containing egui-1x and egui-2x observations")
    args = parser.parse_args()
    if args.emoji or args.color_emoji:
        if args.scale or args.switch or args.mixed or args.fault or args.baseline:
            parser.error("--emoji runs both scales and backends as a separate gate")
        (color_emoji_check if args.color_emoji else emoji_check)(args.binary.resolve(), args.cli.resolve(), args.output.resolve())
        sys.exit(0)
    if args.fault and args.backend != "vello":
        parser.error("--fault requires --backend vello")
    if args.fault and (args.switch or args.mixed):
        parser.error("--fault is a separate gate from --switch and --mixed")
    for scale in ([args.scale] if args.scale else [1, 2]):
        check(args.binary.resolve(), args.cli.resolve(), args.output / f"{args.backend}-{scale}x", scale, args.backend, args.switch, args.mixed, args.fault)
    if not args.scale and not args.fault:
        small, large = [json.loads((args.output / f"{args.backend}-{s}x/observations.json").read_text())
                        for s in (1, 2)]
        for key in ("binary", "fixture", "package", "hz", "adapter"):
            assert small[key] == large[key], key
        for label, frame in small["frames"].items():
            for key in ("width", "height", "size", "rows", "dirty"):
                other = large["frames"][label][key]
                if key in ("width", "height"):
                    # Physical pixel rounding can differ by one logical point.
                    assert abs(float(frame[key]) - float(other)) <= 1, (label, key)
                else:
                    assert frame[key] == other, (label, key)
            assert frame["cells"] == large["frames"][label]["cells"], label
        print("Matched logical geometry, source, build and package at both scales.")

    if args.baseline:
        for scale in ([args.scale] if args.scale else [1, 2]):
            baseline = json.loads((args.baseline / f"egui-{scale}x/observations.json").read_text())
            current = json.loads((args.output / f"{args.backend}-{scale}x/observations.json").read_text())
            assert baseline["fixture"] == current["fixture"]
            for label, frame in baseline["frames"].items():
                for key in ("width", "height", "size", "rows", "dirty", "cells"):
                    assert frame[key] == current["frames"][label][key], (scale, label, key)
        print("Matched baseline logical layout.")
