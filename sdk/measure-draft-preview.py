#!/usr/bin/env python3
"""Paired isolated Linux draft preview measurements. Times include presentation."""
import argparse
import ctypes as C
import hashlib
import json
import os
from pathlib import Path
import subprocess as sp
import tempfile
import time

from qt_xvfb import Desktop, X, XT, child, fingerprint, private_display, window

FIXTURE = Path("crates/qt-novel/tests/fixtures/outline-breakwater.md")
PACKAGE = Path("examples/workbenches/novelist").resolve()
X.XResizeWindow.argtypes = [C.c_void_p, C.c_ulong, C.c_uint, C.c_uint]


def run(binary, cli, out, scale, backend, rounds):
    out.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory() as tmp, private_display(60, scale=scale) as (display, d):
        home = Path(tmp)
        root = home / "project-first"
        root.mkdir()
        agent = home / "agent"
        agent.mkdir()
        (agent / "projects.json").write_text(json.dumps({"projects": [{"path": str(root)}]}))
        draft = root / "Breakwater.md"
        draft.write_bytes(FIXTURE.read_bytes())
        env = dict(HOME=tmp, PATH=os.environ["PATH"], XDG_RUNTIME_DIR=tmp, DISPLAY=display,
                   QT_CODING_AGENT_DIR=str(agent), WINIT_X11_SCALE_FACTOR=str(scale),
                   WGPU_BACKEND="vulkan", QT_PREVIEW_TIMINGS="1", QT_PREVIEW_BACKEND=backend)

        def wb(*args):
            return sp.check_output([cli, "workbench", *args], cwd=root, env=env, text=True).strip()

        package = home / "novelist.wspkg"
        pin = wb("pack", PACKAGE, package)
        wb("install", package, pin)
        wb("enable", pin)
        wb("activate", pin, "graph.story.read", "layout.compose", "manuscript.ui")
        log = out / "app.log"
        samples = []
        with log.open("w") as stderr, child([binary, "--cwd", root, "--no-extensions"],
                                             env=env, cwd=root, stderr=stderr) as app:
            win = window(display, app, scale=scale)
            ui = Desktop(d, win)

            def move(x, y):
                XT.XTestFakeMotionEvent(d, -1, x * scale, y * scale, 0)
                X.XFlush(d)
                time.sleep(.15)

            def button(number=1):
                for down in (1, 0):
                    XT.XTestFakeButtonEvent(d, number, down, 0)
                    X.XFlush(d)
                    if down:
                        time.sleep(.012)
                X.XFlush(d)

            def click(x, y):
                move(x, y)
                button()

            stream = log.open(errors="replace")
            fields, markers, present, partial = {}, [], False, ""
            layouts = []
            def trace():
                nonlocal fields, present, partial
                # stderr can reach EOF in the middle of a Rust formatting call.
                lines = (partial + stream.read()).split("\n")
                partial = lines.pop()
                for line in lines:
                    line = line.strip()
                    if line.startswith("qt-preview egui "):
                        fields = dict(x.split("=", 1) for x in line.split()[2:])
                        layouts.append(int(fields["layout_us"]))
                    elif line.startswith(("qt-vello ready=", "qt-vello-submit ", "qt-vello-present ")):
                        markers.append(line)
                        if line.startswith("qt-vello ready="):
                            present = False
                        elif line.startswith("qt-vello-present "):
                            present = True
                return fields, present

            def settle(label, action, previous=None, changed_key=None):
                trace()
                markers.clear()
                layouts.clear()
                start = time.monotonic()
                action()
                first = last_change = None
                last_hash = None
                frames = []
                valid_since = None
                deadline = start + 12
                while time.monotonic() < deadline:
                    current, ready = trace()
                    digest = hashlib.sha256(ui.pixels(1040 * scale, 200 * scale,
                                                      200 * scale, 160 * scale)).hexdigest()
                    now = time.monotonic()
                    elapsed = (now - start) * 1000
                    if digest != previous and first is None:
                        first = elapsed
                    if digest != last_hash:
                        last_change = now
                        last_hash = digest
                    frames.append((elapsed, digest, ready))
                    valid = bool(current) and (backend == "egui" or ready)
                    if changed_key:
                        key, old = changed_key
                        valid = valid and current.get(key) != old
                    valid_since = (valid_since or now) if valid else None
                    # At 2x the GPU can have several full-resolution frames in
                    # flight after a new draw is recorded. Wait for both a ready
                    # submission and the final pixels to remain stable.
                    quiet = .6 if scale == 2 else .15
                    if (valid_since and digest != previous and last_change
                            and now - max(last_change, valid_since) >= quiet):
                        matching = next(t for t, h, r in frames if h == digest and (backend == "egui" or r))
                        samples.append(dict(action=label, first_change_ms=first,
                                            settled_image_first_ms=matching, stable_ms=elapsed,
                                            hash=digest, trace=dict(current),
                                            layout_us=layouts.copy(), vello=markers.copy(), timeout=False))
                        return digest, dict(current)
                    time.sleep(.003)
                samples.append(dict(action=label, first_change_ms=first, timeout=True,
                                    trace=dict(current), vello=list(dict.fromkeys(markers))))
                sp.run(["import", "-display", display, "-window", hex(win), out / "timeout.png"], check=True)
                (out / "timeout.json").write_text(json.dumps(samples, indent=2))
                raise RuntimeError(f"{label}: no changed stable image with requested backend")

            time.sleep(1.5)
            click(74, 270)
            time.sleep(.8)
            click(350, 815)
            time.sleep(.5)
            click(400, 788)
            time.sleep(.35)
            move(830, 105)
            sp.run(["import", "-display", display, "-window", hex(win), out / "before.png"], check=True)
            assert not trace()[0], "Preview opened before the timed click"
            before = hashlib.sha256(ui.pixels(1040 * scale, 200 * scale,
                                              200 * scale, 160 * scale)).hexdigest()
            current, state = settle("open", button, before)
            sp.run(["import", "-display", display, "-window", hex(win), out / "open.png"], check=True)
            for _ in range(7):
                click(1228, 114)
                time.sleep(.35 if scale == 2 else .1)
            trace()
            # Settle the primed view before starting timed interactions.
            time.sleep(.5)
            current = hashlib.sha256(ui.pixels(1040 * scale, 200 * scale,
                                               200 * scale, 160 * scale)).hexdigest()
            state = dict(trace()[0])
            for i in range(rounds):
                move(1140 if i % 2 == 0 else 1228, 114)
                # Use the percent button's minus neighbour for the reverse step.
                current, state = settle(f"zoom-{i}", button, current, ("size", state["size"]))
                move(1120, 450)
                current, state = settle(f"scroll-{i}", lambda: button(5 if i % 2 == 0 else 4),
                                        current, ("scroll", state["scroll"]))
                def resize():
                    X.XResizeWindow(d, win, (1300 if i % 2 == 0 else 1320) * scale, 880 * scale)
                    X.XFlush(d)
                current, state = settle(f"resize-{i}", resize, current, ("width", state["width"]))
            stream.close()
            sp.run(["import", "-display", display, "-window", hex(win), out / "final.png"], check=True)
        assert draft.read_bytes() == FIXTURE.read_bytes()
        lines = log.read_text().splitlines()
        gpu_us = [float(line.split("=")[1]) for line in lines if line.startswith("qt-vello-gpu total_us=")]
        adapter = next(line.removeprefix("qt-preview-adapter ") for line in lines
                       if line.startswith("qt-preview-adapter "))
        if any(line.startswith("qt-vello-fallback") for line in lines):
            raise RuntimeError("Unexpected renderer fallback")
        result = dict(scale=scale, backend=backend, binary=fingerprint(binary),
                      fixture=fingerprint(FIXTURE), samples=samples,
                      adapter=adapter, hz=60, package=pin,
                      gpu_us=gpu_us, grid="200x160 logical pixels",
                      gpu_timestamps="asynchronous Vello scopes" if gpu_us else "unavailable")
        (out / "samples.json").write_text(json.dumps(result, indent=2))


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("binary", type=Path)
    p.add_argument("cli", type=Path)
    p.add_argument("output", type=Path)
    p.add_argument("--scale", type=int, choices=(1, 2), action="append")
    p.add_argument("--repeats", type=int, default=3)
    p.add_argument("--rounds", type=int, default=3)
    args = p.parse_args()
    if args.repeats < 1 or args.rounds < 1:
        p.error("repeats and rounds must be positive")
    for scale in args.scale or (1, 2):
        for repeat in range(args.repeats):
            for backend in (("egui", "vello") if repeat % 2 == 0 else ("vello", "egui")):
                print(f"{scale}x pair {repeat} {backend}", flush=True)
                run(args.binary.resolve(), args.cli.resolve(), args.output / f"{scale}x-{repeat}-{backend}",
                    scale, backend, args.rounds)


if __name__ == "__main__":
    main()
