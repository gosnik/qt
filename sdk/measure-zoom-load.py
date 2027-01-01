#!/usr/bin/env python3
"""Compare Portfolio wheel motion with Phase 1 under two loopback streams."""
import argparse
import json
import math
import os
from pathlib import Path
import runpy
import statistics
import re
import subprocess
import time

from qt_xvfb import PRESENT, X, XT, fingerprint

editor = runpy.run_path(str(Path(__file__).with_name("measure-editor.py")))


def cpu_ticks():
    fields = Path("/proc/stat").read_text().splitlines()[0].split()
    # guest counters overlap user/nice, iowait is not busy CPU time.
    ticks = list(map(int, fields[1:9]))
    return sum(ticks), ticks[3] + ticks[4]


def scheduler(pid):
    # Linux per-thread run time, runnable queue delay and timeslices.
    # This does not sample Bevy render workers or identify what blocked a thread.
    run, wait, slices = map(int, Path(f"/proc/{pid}/schedstat").read_text().split())
    return run, wait, slices


def render_threads(pid):
    # PipelinedRenderingPlugin names its thread explicitly. Sample only the
    # child that the private display launcher just started.
    count = 0
    for name in Path(f"/proc/{pid}/task").glob("*/comm"):
        try:
            count += name.read_text().strip() == "Render thread"
        except FileNotFoundError:
            continue  # A short-lived worker exited during the sample.
    return count


def run(binary, out, driver, hz, scheduler_trace=False, frame_trace=False, present=None, serial=False, pending=False):
    out.mkdir(parents=True, exist_ok=False)
    icd = Path(f"/usr/share/vulkan/icd.d/{driver}_icd.json").resolve(strict=True)
    with editor["desktop"](binary, hz, trace=frame_trace, pending=pending, serial=serial, present=present, software_icd=icd) as (ui, display, server, root):
        if frame_trace:
            initial_threads = render_threads(server.app_pid)
            if initial_threads != int(not serial):
                raise RuntimeError(f"Unexpected initial Bevy render thread count: {initial_threads}")
        observations = []
        windows = {}

        def observe():
            if not scheduler_trace:
                return None
            return time.monotonic_ns(), scheduler(server.app_pid), scheduler("thread-self")

        def record(phase, index, start, elapsed, prior):
            if prior is None:
                return
            after = observe()
            row = dict(phase=phase, index=index, measured_ms=elapsed,
                       lead_ms=round(start * 1000 - prior[0] / 1e6, 3),
                       interval_ms=round((after[0] - prior[0]) / 1e6, 3))
            for name, old, new in zip(("main", "sampler"), prior[1:], after[1:]):
                delta = [b - a for a, b in zip(old, new)]
                if min(delta) < 0:
                    raise RuntimeError(f"Non-monotonic scheduler counters for {name}")
                row[name] = dict(run_ms=round(delta[0] / 1e6, 3),
                                 wait_ms=round(delta[1] / 1e6, 3), slices=delta[2])
            observations.append(row)

        def memory():
            row = Path(f"/proc/{server.app_pid}/status").read_text().splitlines()
            return {line.split(":")[0]: int(line.split()[1]) / 1024
                    for line in row if line.startswith(("VmRSS:", "VmHWM:"))}

        def capture(name):
            subprocess.run(["import", "-display", display, "-window", hex(ui.win),
                            out / (name + ".png")], check=True)

        def measure(start, sample, before, phase=None):
            while time.monotonic() - start < 2:
                if sample() != before:
                    end = time.monotonic()
                    if frame_trace and phase:
                        windows.setdefault(phase, []).append((int(start * 1e6), int(end * 1e6)))
                    return round(1000 * (end - start), 2)
                time.sleep(.002)
            raise RuntimeError("No changed pixels in measured region")

        def typing(name):
            # Observe the reply only between keystrokes. Exclude the composer,
            # spinner, buttons and scrollbar. Repeated "word " chunks can
            # wrap to the same pixels, so changes are a lower bound.
            def reply():
                return ui.pixels(944, 238, 342, 445)

            ui.click(1010, 750)
            ui.key("a", "Control_L")
            ui.key("x")
            time.sleep(.5)
            values = []
            previous = reply()
            changes = []
            for i in range(18):
                # Each new glyph adds ink on the first line. A caret blink
                # alone must not pass the measurement.
                def sample():
                    return sum(ui.pixels(942, 728, 242, 18)[1::4])
                initial = sample()
                prior = observe()
                start = ui.key("w")
                values.append(measure(start, lambda: abs(sample() - initial) > 4600, False, name))
                record(name, i, start, values[-1], prior)
                time.sleep(.15)
                current = reply()
                if current != previous:
                    changes.append(i)
                previous = current
            if len(changes) < 2:
                raise RuntimeError(f"No sustained visible reply progress during {name} typing")
            result[name + "_reply_changes"] = changes
            capture(name)
            return values

        result = {"build": fingerprint(binary), "idle_mib": memory()}
        attrs = subprocess.check_output(["xwininfo", "-display", display, "-id", hex(ui.win)], text=True)
        result["window"] = [int(re.search(k + r":\s+(\d+)", attrs)[1]) for k in ("Width","Height")]
        assert result["window"] == [1320, 880]
        result["driver"] = str(icd)
        result["requested_xvfb_hz"] = hz
        maps = Path(f"/proc/{server.app_pid}/maps").read_text()
        if driver == "nvidia":
            assert "libGLX_nvidia" in maps and "libvulkan_lvp" not in maps
            assert any(os.readlink(fd).startswith("/dev/nvidia") for fd in
                       Path(f"/proc/{server.app_pid}/fd").iterdir() if fd.exists())
            result["gpu"] = subprocess.check_output([
                "nvidia-smi", "--query-gpu=name,driver_version", "--format=csv,noheader"
            ], text=True).strip().splitlines()
            assert len(result["gpu"]) == 1, "Cannot identify a unique NVIDIA adapter"
        else:
            assert "libvulkan_lvp" in maps
        result["logical_cpus"] = os.cpu_count()
        result["initial_load"] = os.getloadavg()
        for i, query in enumerate(["article", "second"]):
            editor["palette"](ui, query)
            if i:
                editor["palette"](ui, "answer")
            ui.click(1034, 106)
            ui.click(1010, 750)
            ui.key("b" if i else "a")
            time.sleep(.2)
            ui.key("Return")
            time.sleep(.8)
            assert len(server.streams) == i + 1 and len(server.streams[i]) > 2
        total, idle = cpu_ticks()
        start = time.monotonic()
        # Only the visible reply, below the user bubble and above the composer.
        # Sample early, before the growing response needs to scroll. Count
        # presented changes separately from chunks, which may be coalesced.
        previous = ui.pixels(942, 232, 350, 180)
        changes = []
        while time.monotonic() - start < 2:
            current = ui.pixels(942, 232, 350, 180)
            if previous != current:
                changes.append(round(1000 * (time.monotonic() - start), 2))
                previous = current
            time.sleep(.004)
        result["reply_changes_ms"] = changes
        result["reply_chunks"] = sum(start <= t < start + 2 for t in server.streams[1])
        assert len(changes) >= 2 and result["reply_chunks"] > 30
        result["before"] = typing("before")
        ui.key("F6")
        time.sleep(1)
        capture("map")
        atlas = root / "qt/navigation/atlas.json"

        def camera():
            return json.loads(atlas.read_text())["workspace"]["camera"]

        XT.XTestFakeMotionEvent(ui.d, -1, 660, 490, 0)
        X.XFlush(ui.d)
        time.sleep(.5)
        result["wheel"] = []
        result["cameras"] = [camera()]
        for button in [5, 4] * 3:
            for _ in range(3):
                def grid():
                    return ui.pixels(300, 202, 420, 39)
                initial = grid()
                time.sleep(.12)
                assert grid() == initial, "Map changed during stationary control"
                previous = camera()
                prior = observe()
                tick = time.monotonic()
                for down in [1, 0]:
                    XT.XTestFakeButtonEvent(ui.d, button, down, 0)
                X.XFlush(ui.d)
                result["wheel"].append(measure(tick, grid, initial))
                record("wheel", len(result["wheel"]) - 1, tick, result["wheel"][-1], prior)
                time.sleep(.85)
                diff = camera()["scale"] - previous["scale"]
                assert (diff < 0 if button == 5 else diff > 0), diff
            time.sleep(.6)
            current = camera()
            delta = current["scale"] - result["cameras"][-1]["scale"]
            assert (delta < 0 if button == 5 else delta > 0), current
            result["cameras"].append(current)
            if len(result["cameras"]) == 2:
                capture("zoomed")
        result["map_mib"] = memory()
        ui.key("Left", "Alt_L")
        time.sleep(1)
        capture("back")
        result["after"] = typing("after")
        end = time.monotonic()
        total_end, idle_end = cpu_ticks()
        result["host_busy_percent"] = round(100 * (1 - (idle_end - idle) / (total_end - total)), 2)
        result["elapsed"] = end - start
        result["chunks"] = [sum(start <= t <= end for t in ticks) for ticks in server.streams]
        assert len(result["chunks"]) == 2 and min(result["chunks"]) > 16 * (end - start)
        result["end_mib"] = memory()
        server.finish.set()
        deadline = time.monotonic() + 8
        while time.monotonic() < deadline:
            replies = {}
            for file in root.rglob("*.jsonl"):
                cwd = None
                for line in file.read_bytes().splitlines():
                    try:
                        entry = json.loads(line)
                    except json.JSONDecodeError:
                        continue
                    if entry.get("type") == "session":
                        cwd = Path(entry["cwd"]).name
                    message = entry.get("message", {})
                    if message.get("role") == "assistant":
                        replies.setdefault(cwd, []).append(
                            "".join(b.get("text", "") for b in message["content"])
                        )
            # Each request starts before we switch projects. A multiset
            # comparison would accept replies saved to the opposite project.
            counts = dict(zip(("project-first", "project-second"), map(len, server.streams), strict=True))
            if len(set(counts.values())) == 2 and replies == {
                project: ["word " * count] for project, count in counts.items()
            }:
                break
            time.sleep(.1)
        else:
            raise RuntimeError(f"Stream ownership or transcript mismatch: {list(replies)}")
        result["verified_projects"] = sorted(replies)
        result["verified_reply_chunks"] = counts
        for name in ("before", "wheel", "after"):
            values = sorted(result[name])
            result[name + "_ms"] = dict(median=statistics.median(values), p95=values[math.ceil(.95*len(values))-1])
        result["within_50ms"] = all(result[name + "_ms"]["p95"] <= 50 for name in ("before","after"))
        if frame_trace:
            final_threads = render_threads(server.app_pid)
            if final_threads != initial_threads:
                raise RuntimeError("Bevy render thread count changed during measurement")
            result["serial"] = serial
            result["render_threads"] = [initial_threads, final_threads]
            if present:
                result["presentation_request"] = PRESENT[present]
            data = (root / "qt.log").read_bytes()
            result["key_frames_ms"] = {}
            for phase in ("before", "after"):
                samples = editor["stage_samples"](data, windows[phase])
                for sample, observed in zip(samples, result[phase], strict=True):
                    if abs(sum(sample.values()) - observed) > .007:
                        raise RuntimeError("Frame stages do not match observed latency")
                result["key_frames_ms"][phase] = samples
                if pending:
                    rows = editor["pending_observations"](data, windows[phase])
                    result.setdefault("prior_frames", {})[phase] = rows
        if scheduler_trace:
            expected = [(phase, i, value) for phase in ("before", "wheel", "after")
                        for i, value in enumerate(result[phase])]
            if [(o["phase"], o["index"], o["measured_ms"]) for o in observations] != expected:
                raise RuntimeError("Scheduler records do not match input samples")
            result["scheduler"] = observations
        (out / "samples.json").write_text(json.dumps(result, indent=2) + "\n")
        print(json.dumps(result))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--driver", choices=["lvp", "nvidia"], default="lvp")
    parser.add_argument("--hz", type=int, choices=[60, 120], default=60)
    parser.add_argument("--scheduler-trace", action="store_true",
                        help="Record Linux main and sampler thread scheduling around each input")
    parser.add_argument("--frame-trace", action="store_true",
                        help="Pair each chat keystroke with its Bevy frame on Linux")
    parser.add_argument("--pending", action="store_true",
                        help="Count earlier CPU render schedules at input and handoff with --frame-trace")
    parser.add_argument("--serial", action="store_true",
                        help="Use QT’s Linux serial render diagnostic with --frame-trace")
    parser.add_argument("--present", choices=PRESENT, help="Check the render-world presentation request")
    args = parser.parse_args()
    if args.pending and not args.frame_trace:
        parser.error("--pending requires --frame-trace")
    if args.serial and not args.frame_trace:
        parser.error("--serial requires --frame-trace")
    if args.present and not args.frame_trace:
        parser.error("--present requires --frame-trace")
    run(args.binary.resolve(), args.output, args.driver, args.hz, args.scheduler_trace, args.frame_trace, args.present, args.serial, args.pending)
