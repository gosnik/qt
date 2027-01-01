#!/usr/bin/env python3
"""Run QT on a new, private Xvfb server. Sample visible motion, not GPU FPS."""
import argparse
from contextlib import contextmanager
import threading
import ctypes as C
import json
import math
import os
from pathlib import Path
import subprocess as sp
from tempfile import TemporaryDirectory
import time

from qt_xvfb import (
    PRESENT, X, XT, XImage, check_presentation, check_window_samples,
    child, private_display, trace_environment, window,
)


def fixture(root, count):
    home = root / "qt"
    (home / "navigation").mkdir(parents=True)
    projects, positions = [], {}
    for name, x, y in [("project-first", 0, 0), ("project-second", -364, 0),
                       ("north", 0, -254), ("south", 0, 254), ("east", 364, 0)]:
        path = root / name
        path.mkdir()
        (path / "Notes.md").write_text(f"# {name}\n")
        projects.append({"path": str(path)})
        positions["path:" + str(path)] = {"x": x, "y": y}
    for i in range(count - 5):
        path = root / f"archive-{i:04}"
        path.mkdir()
        projects.append({"path": str(path)})
        positions["path:" + str(path)] = {"x": (i % 32 - 16) * 364, "y": (i // 32 + 2) * 254}
    (home / "projects.json").write_text(json.dumps({"projects": projects}))
    atlas = home / "navigation/atlas.json"
    atlas.write_text(json.dumps({"version": 1, "workspace": {
        "lens": "Activity", "marks": {}, "positions": positions,
        "camera": {"center": {"x": 0, "y": 0}, "scale": 2.15}}}))
    return home, atlas


# Omit the moving dark card edge in the heading strip. Only bright egui
# lettering and the status dot should count toward overlay motion.
BRIGHT = bytes(int(value >= 160) for value in range(256))


def pixels(d, win):
    # One read for both layers prevents split-frame samples.
    image = X.XGetImage(d, win, 316, 205, 480, 66, C.c_ulong(-1), 2)
    if not image:
        raise RuntimeError("Lost private QT surface")
    try:
        src = C.cast(image, C.POINTER(XImage)).contents
        return (C.string_at(src.data, 30 * src.stride),
                C.string_at(src.data + 43 * src.stride, 23 * src.stride).translate(BRIGHT))
    finally:
        X.XDestroyImage(image)


@contextmanager
def board_meter(enabled, app):
    """Whole-board readings only. Never infer per-process power from them."""
    samples = []
    if not enabled:
        yield samples
        return
    maps = Path(f"/proc/{app.pid}/maps").read_text()
    if "libGLX_nvidia" not in maps or "libvulkan_lvp" in maps:
        raise RuntimeError("Expected the NVIDIA driver")
    names = sp.check_output(["nvidia-smi", "--query-gpu=name,driver_version",
                             "--format=csv,noheader"], text=True).strip().splitlines()
    if len(names) != 1:
        raise RuntimeError("A single NVIDIA board is required")
    with child(["nvidia-smi", "--query-gpu=power.draw", "--format=csv,noheader,nounits",
                "--loop-ms=200"], stdout=sp.PIPE, text=True) as proc:
        def collect():
            for line in proc.stdout:
                samples.append((time.perf_counter(), line.strip()))

        reader = threading.Thread(target=collect, daemon=True)
        reader.start()
        yield samples
    reader.join(timeout=2)
    if reader.is_alive() or not samples:
        raise RuntimeError("Board telemetry unavailable")
    samples[:] = [(t, float(watts)) for t, watts in samples]


def motion(d, win, seconds, log):
    def move(x):
        XT.XTestFakeMotionEvent(d, -1, x, 260, 0)
        X.XFlush(d)

    move(270)
    time.sleep(.3)
    before = pixels(d, win)
    previous = before
    changes = [[], []]
    trace_start = log.stat().st_size
    XT.XTestFakeButtonEvent(d, 1, 1, 0)
    start = time.perf_counter()
    samples = seconds * 240
    late = 0
    for n in range(samples):
        deadline = start + n / 240
        time.sleep(max(0, deadline - time.perf_counter()))
        late += time.perf_counter() - deadline > 1 / 240
        if n % 2 == 0:
            move(270 + 2 * (60 - abs(n // 2 % 120 - 60)))
        current = pixels(d, win)
        now = time.perf_counter() - start
        for i, value in enumerate(current):
            if value != previous[i]:
                changes[i].append(now)
        previous = current
    trace_end = log.stat().st_size
    move(270)
    XT.XTestFakeButtonEvent(d, 1, 0, 0)
    X.XFlush(d)
    time.sleep(1)
    after = pixels(d, win)
    result = {"late_samples": late, "samples": samples, "seconds": seconds}
    for i, name in enumerate(["grid", "heading"]):
        t = changes[i]
        intervals = sorted((b-a) * 1000 for a, b in zip(t, t[1:]))
        if not intervals:
            raise RuntimeError(f"{name} did not move, inspect the saved window")
        result[name] = {
            "changes": len(t), "changes_per_second": round(len(t)/seconds, 2),
            "p95_ms": round(intervals[math.ceil(.95*len(intervals))-1], 2),
            "max_ms": round(max(intervals), 2), "returned": before[i] == after[i]}
    result["unpaired_samples"] = len(set(changes[0]) ^ set(changes[1]))
    return result, trace_start, trace_end, start


def summarize_trace(log, start, end):
    rows = [tuple(map(int, line.split()[1:])) for line in log.read_bytes()[start:end].decode(errors="replace").splitlines()
            if line.startswith("qt-frame-us ")]
    moving = [row for row in rows if row[0] == 120]
    if len(moving) < 2:
        raise RuntimeError("No 120 Hz camera requests recorded. Use a QT_FRAME_TIMINGS build.")
    def stats(index):
        # The first moving frame may follow the full idle wait.
        values = sorted(row[index] for row in moving[1:])
        return [round(values[math.ceil(q * len(values))-1] / 1000, 2) for q in (.5, .95)]
    return {"moving_updates": len(moving), "start_interval_ms_p50_p95": stats(1),
            "main_schedule_ms_p50_p95": stats(2)}


def run(binary, hz, seconds, out, trace, count, present=None, window_samples=None, power=False):
    environment = trace_environment(binary) if trace else {}
    with TemporaryDirectory() as folder, private_display(hz) as (display, d):
        root = Path(folder)
        home, atlas = fixture(root, count)
        env = dict(HOME=folder, PATH=os.environ["PATH"], DISPLAY=display,
                   QT_CODING_AGENT_DIR=str(home), XDG_RUNTIME_DIR=folder, WGPU_BACKEND="vulkan")
        log = root / "qt.log"
        if power:
            env["VK_DRIVER_FILES"] = str(Path("/usr/share/vulkan/icd.d/nvidia_icd.json").resolve(strict=True))
        if trace:
            env["QT_FRAME_TIMINGS"] = "1"
        if present:
            env.update(QT_EDITOR_PHASES="1", QT_EDITOR_PRESENT=present)
        if window_samples is not None:
            env.update(QT_EDITOR_PHASES="1", QT_EDITOR_SAMPLES=str(window_samples))
        with log.open("wb") as stderr, child([binary, "--cwd", root / "project-first",
                    "--no-extensions"], env=env, cwd=root, stderr=stderr) as app:
            win = window(display, app)
            X.XSetInputFocus(d, win, 2, 0)
            X.XFlush(d)
            time.sleep(1)
            key = X.XKeysymToKeycode(d, X.XStringToKeysym(b"F6"))
            for pressed in [1, 0]:
                XT.XTestFakeKeyEvent(d, key, pressed, 0)
            X.XFlush(d)
            time.sleep(3)
            check_presentation(log, present)
            check_window_samples(log, window_samples)
            if out:
                sp.run(["import", "-display", display, "-window", hex(win), out / f"{hz}.png"], check=True)
            proc = Path(f"/proc/{app.pid}/stat")
            def cpu():
                return sum(map(int, proc.read_text().split()[13:15])) / os.sysconf("SC_CLK_TCK")
            with board_meter(power, app) as samples:
                t, initial = time.perf_counter(), cpu()
                time.sleep(4)
                idle = (cpu()-initial) / (time.perf_counter()-t)
                result, start, end, pan = motion(d, win, seconds, log)
            if power:
                result["board"] = sp.check_output(["nvidia-smi", "--query-gpu=name,driver_version",
                                                   "--format=csv,noheader"], text=True).strip()
                for name, begin, duration in [("idle", t, 4), ("pan", pan, seconds)]:
                    values = [[round(stamp - begin, 3), watts] for stamp, watts in samples
                              if begin <= stamp < begin + duration]
                    if len(values) < duration * 3:
                        raise RuntimeError(f"Insufficient board samples during {name}")
                    result[name + "_board_watts"] = values
            if window_samples is not None:
                result["window_samples"] = window_samples
            if present:
                result["presentation_request"] = present
            if trace:
                result.update(summarize_trace(log, start, end), environment=environment)
            result.update(projects=count, xvfb_hz=hz, idle_cpu_percent=round(100*idle, 1),
                          camera=json.loads(atlas.read_text())["workspace"]["camera"])
            center = result["camera"]["center"]
            if (not all(result[k]["returned"] for k in ("grid", "heading"))
                    or max(abs(center["x"]), abs(center["y"])) > .001
                    or abs(result["camera"]["scale"] - 2.15) > .001):
                raise RuntimeError("Closed drag did not restore the camera and both pixel strips")
            # Click southeast of the minimap center after measurement. Confirm
            # the persisted camera really followed the hit on both map sizes.
            XT.XTestFakeMotionEvent(d, -1, 1235, 756, 0)
            X.XFlush(d)
            time.sleep(.15)
            for pressed in [1, 0]:
                XT.XTestFakeButtonEvent(d, 1, pressed, 0)
                X.XFlush(d)
                time.sleep(.08)
            time.sleep(1)
            moved = json.loads(atlas.read_text())["workspace"]["camera"]
            if min(moved["center"].values()) <= 0 or moved["scale"] != result["camera"]["scale"]:
                raise RuntimeError(f"Minimap click failed: {moved}")
            result["minimap_click"] = moved["center"]
            print(json.dumps(result), flush=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("--screenshots", type=Path)
    parser.add_argument("--trace", action="store_true", help="record Bevy main schedule timings")
    parser.add_argument("--window-samples", type=int, choices=(1, 4),
                        help="Override and verify the window camera MSAA sample count")
    parser.add_argument("--present", choices=PRESENT, help="Check the requested surface mode")
    parser.add_argument("--nvidia-power", action="store_true", help="Sample whole-board watts on a single NVIDIA GPU")
    parser.add_argument("--projects", type=int, choices=[5, 1000], default=5)
    parser.add_argument("--seconds", type=int, default=6, choices=range(1, 61))
    parser.add_argument("--hz", type=int, nargs="+", default=[60, 120], choices=[60, 120, 144, 240])
    args = parser.parse_args()
    if args.window_samples is not None and not args.trace:
        parser.error("--window-samples requires --trace")
    if args.present and not args.trace:
        parser.error("--present requires --trace")
    if args.screenshots:
        args.screenshots.mkdir(exist_ok=False, parents=True)
    for refresh in args.hz:
        run(args.binary.resolve(), refresh, args.seconds, args.screenshots, args.trace, args.projects, args.present, args.window_samples, args.nvidia_power)
