#!/usr/bin/env python3
"""Compare visible Kinematics motion with Bevy requests in a private Linux window."""

import argparse
import json
import math
import os
import time
from pathlib import Path
from tempfile import TemporaryDirectory

from qt_xvfb import Desktop, child, private_display, window


def arm_angle(image):
    # The pale first link is the only near-white feature in this dark
    # 120x120 crop. Exclude the mint hub and dim grid. Xvfb uses 32 bpp.
    if len(image) != 120 * 120 * 4:
        raise RuntimeError("Expected a 32-bit Xvfb pixel buffer")
    x = y = 0
    for i in range(0, len(image), 4):
        if min(image[i:i + 3]) >= 180:
            row, column = divmod(i // 4, 120)
            x += column - 59.5
            y += 59.5 - row
    if not x and not y:
        raise RuntimeError("Missing first arm link")
    return math.degrees(math.atan2(y, x))


def sample(ui, log, hz, seconds):
    # Only the shoulder and adjacent rotating link. Text updates, the cursor
    # and the rate picker cannot register as visible movement here.
    def shoulder():
        return ui.pixels(537, 476, 120, 120)

    time.sleep(0.7)
    offset = log.stat().st_size
    previous = shoulder()
    changes = []
    poses = []
    late = 0
    start = time.monotonic()
    for n in range(seconds * 240):
        deadline = start + n / 240
        time.sleep(max(0, deadline - time.monotonic()))
        current = shoulder()
        now = time.monotonic()
        late += now - deadline > 1 / 240
        if hz and n % 120 == 0:
            poses.append((now, current))
        if current != previous:
            changes.append(now)
        previous = current
    elapsed = time.monotonic() - start
    requests = [
        int(line.split()[1])
        for line in log.read_bytes()[offset:].splitlines()
        if line.startswith(b"qt-frame-us ")
    ]
    if set(requests) != {hz}:
        raise RuntimeError(f"Expected {hz} Hz, saw {set(requests)}")
    if hz and len(changes) < 2:
        raise RuntimeError(f"Missing visible arm motion at {hz} Hz")
    if not hz and changes:
        raise RuntimeError("Hidden or paused view kept moving")
    intervals = sorted((b - a) * 1000 for a, b in zip(changes, changes[1:]))
    # Unwrap half-second observations after sampling so calculating the
    # centroid never delays a timed pixel capture.
    speed = None
    if poses:
        angles = [arm_angle(image) for _, image in poses]
        rotation = sum(math.remainder(b - a, 360) for a, b in zip(angles, angles[1:]))
        speed = round(rotation / (poses[-1][0] - poses[0][0]), 2)
        if not 33 <= speed <= 39:
            raise RuntimeError(f"Expected approximately 36 degrees/s, saw {speed}")
    # Motion and suspension are correctness checks. Report any shortfall
    # separately, without treating the virtual refresh setting as scanout.
    return {
        "requested_hz": hz,
        "degrees_per_second": speed,
        "schedules_per_second": round(len(requests) / elapsed, 2),
        "changes_per_second": round(len(changes) / elapsed, 2),
        "observed_fraction_of_request": round(len(changes) / (elapsed * hz), 3)
        if hz else None,
        "p95_ms": round(intervals[math.ceil(len(intervals) * 0.95) - 1], 2)
        if intervals else None,
        "late_samples": late,
        "samples": seconds * 240,
    }


def run(binary, refresh, seconds):
    with TemporaryDirectory() as folder, private_display(refresh) as (display, d):
        root = Path(folder)
        project = root / "project-first"
        project.mkdir()
        home = root / "qt"
        home.mkdir()
        (home / "projects.json").write_text(json.dumps({"projects": [{"path": str(project)}]}))
        log = root / "qt.log"
        env = dict(
            HOME=folder, PATH=os.environ["PATH"], DISPLAY=display,
            QT_CODING_AGENT_DIR=str(home), XDG_RUNTIME_DIR=folder,
            WGPU_BACKEND="vulkan", QT_FRAME_TIMINGS="1",
        )
        with log.open("wb") as stderr, child(
            [binary, "--cwd", project, "--no-extensions"], env=env, cwd=root, stderr=stderr
        ) as app:
            ui = Desktop(d, window(display, app))

            def click(x, y):
                ui.click(x, y)
                time.sleep(0.25)

            time.sleep(1)
            click(320, 80)   # Focus the Editor dock
            click(1273, 28)  # Panels
            click(1173, 407)  # Kinematics
            click(304, 126)  # Play
            result = {"xvfb_hz": refresh, "rates": []}
            for i, hz in enumerate((15, 30, 60, 120)):
                click(415, 130)
                click(384, 166 + 35 * i)
                result["rates"].append(sample(ui, log, hz, seconds))
            click(320, 80)
            result["hidden"] = sample(ui, log, 0, 3)
            click(416, 80)
            result["resumed"] = sample(ui, log, 120, 2)
            click(304, 126)
            result["paused"] = sample(ui, log, 0, 3)
            print(json.dumps(result))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("--hz", type=int, choices=(60, 120), default=120)
    parser.add_argument("--seconds", type=int, choices=range(2, 61), default=6)
    args = parser.parse_args()
    run(args.binary.resolve(), args.hz, args.seconds)
