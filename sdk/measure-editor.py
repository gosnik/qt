#!/usr/bin/env python3
"""Check Linux release editor and cached project latency on isolated Xvfb."""

import argparse
import hashlib
import json
import math
import mmap
import os
import statistics
import subprocess
import sys
import tempfile
import threading
import time
from collections import Counter
from contextlib import contextmanager, redirect_stdout
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

from qt_xvfb import (
    MARKDOWN_BUTTON, PRESENT, XT, X, Desktop, check_presentation, check_window_samples,
    child, fingerprint, private_display, trace_environment, window,
)

ROOT = Path(__file__).resolve().parent.parent


def verify_driver(driver, icd, pid):
    """Check the measured process, then identify the sole selected adapter."""
    maps = Path(f"/proc/{pid}/maps").read_text()
    if driver == "nvidia":
        if "libGLX_nvidia" not in maps or "libvulkan_lvp" in maps:
            raise RuntimeError("Measured process did not load the NVIDIA driver")
        devices = []
        for fd in Path(f"/proc/{pid}/fd").iterdir():
            try:
                devices.append(os.readlink(fd))
            except FileNotFoundError:
                pass
        if not any(device.startswith("/dev/nvidia") for device in devices):
            raise RuntimeError("Measured process has no NVIDIA device open")
        names = subprocess.check_output(
            ["nvidia-smi", "--query-gpu=name", "--format=csv,noheader"], text=True
        ).strip().splitlines()
    else:
        if "libvulkan_lvp" not in maps or "libGLX_nvidia" in maps:
            raise RuntimeError("Measured process did not load the software Vulkan driver")
        env = {"PATH": os.environ["PATH"], "VK_DRIVER_FILES": str(icd)}
        summary = subprocess.check_output(
            ["vulkaninfo", "--summary"], env=env, stderr=subprocess.DEVNULL, text=True
        )
        names = [line.split("=", 1)[1].strip() for line in summary.splitlines()
                 if line.strip().startswith("deviceName") and "=" in line]
    if len(names) != 1 or not names[0]:
        raise RuntimeError("Cannot identify a unique Vulkan adapter")
    return dict(driver=driver, driver_icd=str(icd), device_name=names[0])

class Stream(BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def do_POST(self):
        if self.path != "/v1/chat/completions":
            self.send_error(404)
            return
        self.rfile.read(int(self.headers["Content-Length"]))
        self.send_response(200)
        self.send_header("Content-Type", "text/event-stream")
        self.end_headers()
        ticks = []
        self.server.streams.append(ticks)
        try:
            for _ in range(1800):
                self.wfile.write(
                    b'data: {"choices":[{"delta":{"content":"word "}}]}\n\n'
                )
                self.wfile.flush()
                ticks.append(time.monotonic())
                if self.server.finish.wait(0.05):
                    break
            self.wfile.write(
                b'data: {"choices":[{"delta":{},"finish_reason":"stop"}]}\n\ndata: [DONE]\n\n'
            )
        except OSError:
            return


def article(mixed_prose, manuscript=False):
    if manuscript:
        paragraphs = []
        for i in range(650):
            if i and i % 100 == 0:
                paragraphs.append(f"# Interlude {i // 100}\n\n")
            paragraphs.append(
                f"Chapter {i + 1}: The harbour light returns across the water. "
                f"**The signal** meets _the tide_ beside [the quay](notes-{i}.md). "
                "שלום and مرحبا mark the next turn in the story.\n\n"
            )
        return ("".join(paragraphs) + "# Coda\n\nThe final light rests beside the quay.\n").encode()
    if mixed_prose:
        return "".join(
            f"{i:04} — The signal arrived from the north. שלום and مرحبا here, "
            "a new light glowed in the mist.\n"
            for i in range(1200)
        ).encode("utf-8")
    return (ROOT / "workspace-engine-architecture-plugin-handover.md").read_bytes()


def fixture(root, port, source):
    home = root / "qt"
    home.mkdir()
    projects = [root / "project-first", root / "project-second"]
    for path in projects:
        path.mkdir()
    (projects[0] / "article.md").write_bytes(source)
    (projects[1] / "answer.rs").write_text(
        'fn main() { println!("Second project"); }\n'
    )
    (home / "projects.json").write_text(
        json.dumps({"projects": [{"path": str(p)} for p in projects]})
    )
    instance = {
        "id": "measure",
        "name": "Local stream",
        "kind": "openai-compatible",
        "baseUrl": f"http://127.0.0.1:{port}",
        "enabled": True,
        "models": [
            {"name": "fixture-code", "contextWindow": 128000, "maxTokens": 4096}
        ],
    }
    (home / "settings.json").write_text(
        json.dumps(
            {
                "ollama": {"instances": [instance]},
                "defaultProvider": "openai-compatible:measure",
                "defaultModel": "fixture-code",
                "retry": {"enabled": False},
            }
        )
    )
    return home


def present_layer(folder, env):
    """Build a temporary explicit layer. Only the QT child can discover it."""
    source = Path(__file__).with_name("qt-present-layer.c").resolve()
    library = folder / "present.so"
    subprocess.run(["cc", "-std=c11", "-O2", "-Wall", "-Wextra", "-Werror",
                    "-fPIC", "-shared", "-o", library, source], check=True)
    name = "VK_LAYER_QT_present"
    layer = dict(name=name, type="GLOBAL", library_path=str(library), api_version="1.3.0",
                 implementation_version="1", description="QT SDK presentation timings")
    (folder / "present.json").write_text(json.dumps(dict(file_format_version="1.1.2", layer=layer)))
    env.update(VK_LAYER_PATH=str(folder), VK_INSTANCE_LAYERS=name)
    return dict(source_sha256=fingerprint(source), library_sha256=fingerprint(library))


@contextmanager
def desktop(
    binary, hz, trace=False, serial=False, present=None, window_samples=None, model=None,
    viewport=False, mixed_prose=False, second_draft=False, pending=False, large_source=None, no_pages=False, outline_probe=False, software_icd=None,
    manuscript=False, render_trace=False, wayland=False, vulkan_trace=False,
):
    if wayland:
        from qt_wayland import private_wayland
    with (
        tempfile.TemporaryDirectory() as folder,
        (private_wayland(sample_pixels=True) if wayland else private_display(hz)) as (display, d),
        ThreadingHTTPServer(("127.0.0.1", 0), Stream) as server,
    ):
        root = Path(folder)
        server.streams = []
        server.trace = trace
        server.finish = threading.Event()
        threading.Thread(target=server.serve_forever, daemon=True).start()
        server.original = article(mixed_prose, manuscript)
        home = fixture(root, server.server_port, server.original)
        if large_source is not None:
            (root / "project-first/Beacon.rs").write_bytes(large_source)
        if second_draft:
            (root / "project-first/Harbour.md").write_bytes(b"harbour\n")
        env = {
            "HOME": folder,
            "PATH": os.environ["PATH"],
            "DISPLAY": display,
            "QT_EDITOR_TIMINGS": "1",
            "QT_CODING_AGENT_DIR": str(home),
            "XDG_RUNTIME_DIR": folder,
            "WGPU_BACKEND": "vulkan",
        }
        if wayland:
            # Only the nested compositor sees the private X display.
            del env["DISPLAY"]
            for key in ("XDG_RUNTIME_DIR", "XDG_SESSION_TYPE", "WAYLAND_DISPLAY"):
                env[key] = display[key]
        if software_icd:
            env["VK_DRIVER_FILES"] = str(software_icd)
        if outline_probe:
            env["QT_OUTLINE_INCREMENTAL"] = "1"
            env["QT_OUTLINE_TIMINGS"] = "1"
        if viewport:
            env["QT_EDITOR_VIEWPORT"] = "1"
        if no_pages:
            env["QT_EDITOR_NO_PAGES"] = "1"
        if model:
            env["QT_EDITOR_WORKLOAD"] = "1"
            file = home / "settings.json"
            settings = json.loads(file.read_text())
            settings["llama"] = {
                "models": [{"id": "smol", "name": "smol", "path": str(model.resolve()),
                            "contextWindow": 2048}],
                "backend": {"enabled": True, "gpuLayers": 0},
                "context": {"threads": 4, "batchThreads": 4},
                "generation": {"temperature": 0, "maxOutputTokens": 128},
            }
            file.write_text(json.dumps(settings))
        if trace:
            env["QT_FRAME_TIMINGS"] = "1"
            env["QT_EDITOR_PHASES"] = "1"
        if pending:
            env["QT_EDITOR_PENDING"] = "1"
        if render_trace:
            env["QT_EDITOR_RENDER_TRACE"] = "1"
        if vulkan_trace:
            layer_path = root / "vk-layer"
            layer_path.mkdir()
            server.present_layer = present_layer(layer_path, env)
        server.pending = pending
        server.render_trace = render_trace
        server.viewport = viewport
        server.formatted = False
        if present:
            env["QT_EDITOR_PRESENT"] = present
        if window_samples is not None:
            env["QT_EDITOR_SAMPLES"] = str(window_samples)
        if serial:
            env["QT_EDITOR_SERIAL_TRACE"] = "1"
        log = root / "qt.log"
        try:
            with (
                log.open("wb") as stderr,
                child(
                    [binary, "--cwd", root / "project-first", "--no-extensions"],
                    env=env,
                    cwd=root,
                    stderr=stderr,
                ) as app,
            ):
                if wayland:
                    with redirect_stdout(sys.stderr):
                        d.attach(app, expected_rect=dict(x=0, y=0, width=1320, height=880))
                    ui = d.xdisplay
                else:
                    ui = Desktop(d, window(display, app))
                time.sleep(1)
                check_presentation(log, present)
                check_window_samples(log, window_samples)
                if model and f"qt-workload pid {app.pid}" not in log.read_text().splitlines():
                    raise RuntimeError("Rebuild qt-app with --features editor-load-probe")
                server.app_pid = app.pid
                yield ui, display, server, root
                if wayland:
                    d.check()
        finally:
            server.shutdown()


def start_streams(ui, server, project="project-first"):
    server.stream_project = project
    ui.click(1034, 106)  # Companion → Chat
    for i in range(2):
        if i:
            ui.click(170, 66)
            ui.click(57, 105)
            time.sleep(0.25)
        ui.click(1010, 750)
        ui.key("a" if i == 0 else "b")
        time.sleep(0.1)
        ui.key("Return")
        time.sleep(0.7)
        if len(server.streams) != i + 1 or len(server.streams[i]) < 2:
            raise RuntimeError("Local assistant did not start streaming")


def palette(ui, query, *, settle=0.75):
    # Inject the entire chord together, including the modifier release.
    ui.key("k", "Control_L")
    time.sleep(0.25)
    for key in query:
        ui.key(key)
        time.sleep(0.04)
    time.sleep(0.12)
    ui.key("Return")
    time.sleep(settle)


def text_pixels(ui):
    # The upper row is prose ink. The lower one contains the Rust function.
    # Exclude the caret and the animated Navigator and Companion.
    # Omit the focus border at y=218 while retaining a single X11 read.
    region = ui.pixels(500, 185, 120, 50)
    stride = len(region) // 50
    return region[:30 * stride] + region[36 * stride:]


def prepare(ui, streams, server, *, peek=False):
    palette(ui, "article")
    if not server.formatted and not server.viewport:
        # Preserve the original raw-source workload now that Page is the default.
        ui.click(*MARKDOWN_BUTTON)
        time.sleep(.5)
    if peek:
        # This trial requires the draft to stay unsaved across many seconds.
        ui.click(391, 815)  # Manuscript → View
        time.sleep(.3)
        ui.click(383, 787)  # Autosave
        time.sleep(.25)
        ui.key("Escape")
    if streams and not peek:
        start_streams(ui, server)
    ui.click(410, 241)
    ui.key("Home", "Control_L")
    time.sleep(0.35)
    sample = lambda: text_pixels(ui)
    first = sample()
    palette(ui, "second")
    palette(ui, "answer")
    second = sample()
    if peek:
        start_streams(ui, server, project="project-second")
        palette(ui, "first")
    else:
        ui.key("Left", "Alt_L")
        time.sleep(0.6)
    if first == second or first != sample():
        raise RuntimeError("Failed to warm both projects")
    ui.click(410, 241)
    ui.key("Home", "Control_L")
    XT.XTestFakeMotionEvent(ui.d, -1, 680, 34, 0)
    X.XFlush(ui.d)
    time.sleep(0.3)
    ui.key("w")
    time.sleep(0.35)
    inserted = sample()
    if inserted in (first, second):
        raise RuntimeError("Missing first-row insertion")
    if peek:
        # Reveal chrome before comparing the project name across dismissals.
        XT.XTestFakeMotionEvent(ui.d, -1, 1100, 845, 0)
        X.XFlush(ui.d)
        time.sleep(0.6)
    else:
        ui.key("BackSpace")
        time.sleep(0.25)
        if sample() != first:
            raise RuntimeError("Could not restore the original text")
    return sample, first, second, inserted


def prepare_peek(ui, server):
    return prepare(ui, True, server, peek=True)


def measure_peek(ui, refs, root, server, count, *, local=False):
    sample, first, _, inserted = refs
    path = root / "project-first/article.md"
    original = server.original

    def check_draft():
        tabs = [tab for file in (root / "qt/recovery").glob("*.json")
                for tab in json.loads(file.read_bytes())["tabs"]
                if tab["path"] == "article.md"]
        if (len(tabs) != 1 or tabs[0].get("selection") != [1, 1]
                or tabs[0].get("text", "").encode() != b"w" + original):
            raise RuntimeError("Wrong draft bytes or caret in editor checkpoint")

    def title():
        return ui.pixels(22, 56, 190, 20)

    def editor():
        # Outside the overlay shadow, focus border and blinking caret.
        return ui.pixels(365, 222, 470, 265)

    def project():
        # The preview covers the project name. Check it after every dismissal.
        return ui.pixels(121, 14, 100, 18) + ui.pixels(281, 97, 80, 16)

    closed = title()
    draft = editor()
    origin = project()
    ui.key("F4")
    time.sleep(0.5)
    opened = title()
    ui.key("Escape")
    time.sleep(0.5)
    if opened == closed or title() != closed or editor() != draft:
        raise RuntimeError("Failed to calibrate the Activity summary")
    # System-wide contention is uncontrolled on a shared host. Record the
    # aggregate CPU counters outside the input-to-visible intervals.
    def cpu():
        with open("/proc/stat") as counters:
            ticks = list(map(int, counters.readline().split()[1:9]))
        return sum(ticks), sum(ticks[3:5])

    check_draft()
    intermediate = []
    intervals = []
    for cycle in range(count + 2):
        if cycle == 2:
            total, idle = cpu()
        for key, before, expected in [("F4", closed, opened), ("Escape", opened, closed)]:
            time.sleep(0.13)
            if title() != before or editor() != draft:
                raise RuntimeError(f"Unexpected preview or editor before {key}")
            press = ui.key(key)
            first_change = None
            while (pixels := title()) != expected:
                if pixels != before and first_change is None:
                    first_change = (time.monotonic(), pixels)
                if time.monotonic() - press > 2:
                    raise RuntimeError(f"Missing exact Activity pixels after {key}")
                time.sleep(0.002)
            intervals.append((press, time.monotonic()))
            if first_change and cycle >= 2:
                changed, pixels = first_change
                rows = [i // (190 * 4) for i, (a, b) in enumerate(zip(pixels, expected)) if a != b]
                intermediate.append((key, min(rows), max(rows), (intervals[-1][1] - changed) * 1000))
            if key == "Escape" and project() != origin:
                raise RuntimeError("Preview changed the active project or file")
            if editor() != draft or sample() != inserted:
                raise RuntimeError(f"Project or unsaved draft changed after {key}")
    end = intervals[-1][1]
    total_end, idle_end = cpu()
    if local:
        (root / "qt/check-index").touch()
    measured = intervals[4:]
    start = measured[0][0]
    counts = [sum(start <= t <= end for t in ticks) for ticks in server.streams]
    if len(counts) != 2 or min(counts) < (end - start) * 15:
        raise RuntimeError("Both streams must remain active during previews")
    result = dict(stream_deltas=counts, measured_transitions=len(measured), warmup_transitions=4,
                  host_busy_percent=round(100 * (1 - (idle_end - idle) / (total_end - total)), 1),
                  title_sha256=hashlib.sha256(opened).hexdigest(),
                  draft_sha256=hashlib.sha256(draft).hexdigest())
    result["partial_frames"] = {}
    for key in ("F4", "Escape"):
        partial = [entry for entry in intermediate if entry[0] == key]
        if partial:
            result["partial_frames"][key] = dict(
                rows=[min(p[1] for p in partial), max(p[2] for p in partial)],
                remaining_ms=summary([p[3] for p in partial]))
    if local:
        spans = [tuple(int(field) / 1e6 for field in line.split()[3:])
                 for line in (root / "qt.log").read_bytes().splitlines()
                 if line.startswith(b"qt-workload generated ")]
    for name, pairs in [("open", measured[::2]), ("close", measured[1::2])]:
        result[name + "_ms"] = summary([(b - a) * 1000 for a, b in pairs])
        if local:
            overlap = sum(any(a <= press <= shown <= b for a, b in spans)
                          for press, shown in pairs)
            if not overlap:
                raise RuntimeError(f"No {name} overlapped a completed generation")
            result[name + "_inside_generation"] = overlap
    check_draft()
    result["verified_draft_checkpoints"] = 2
    if path.read_bytes() != original:
        raise RuntimeError("Preview unexpectedly saved the draft")
    # No refocus click. Escape must have returned typing to the same buffer.
    ui.key("BackSpace")
    time.sleep(0.3)
    if sample() != first:
        raise RuntimeError("Escape did not restore editor input")
    if server.trace:
        windows = [(int(press * 1e6), int(shown * 1e6)) for press, shown in intervals]
        result["preview_stages_ms"] = stage_timings(
            (root / "qt.log").read_bytes(), windows, summary, ("open", "close")
        )
    return result


def finish_streams(ui, refs, root, server):
    """Finish both streams during a final edit outside the timing window."""
    sample, first, _, inserted = refs
    ui.key("w")
    start = time.monotonic()
    while sample() != inserted:
        if time.monotonic() - start > 2:
            raise RuntimeError("Could not start final edit")
        time.sleep(0.002)
    counts = complete_replies(root, server)
    ui.key("BackSpace")
    time.sleep(0.25)
    if sample() != first:
        raise RuntimeError("Editor failed to restore after stream completion")
    return counts


def saved_replies(root):
    """Match the two fixture threads by project and their distinct user prompts."""
    threads = []
    for path in root.rglob("*.jsonl"):
        cwd = None
        messages = []
        for line in path.read_bytes().splitlines():
            try:
                entry = json.loads(line)
            except json.JSONDecodeError:
                return None  # An append may still be in progress.
            if entry.get("type") == "session":
                cwd = entry["cwd"]
            message = entry.get("message", {})
            role = message.get("role")
            if role in ("user", "assistant"):
                content = message["content"]
                if not isinstance(content, str):
                    content = "".join(b.get("text", "") for b in content)
                messages.append((role, content))
        if messages:
            threads.append((cwd, messages))
    return threads


def complete_replies(root, server):
    start = time.monotonic()
    server.finish.set()
    # Leave the desktop alone until both assistant replies are durable.
    project = str(root / server.stream_project)
    while time.monotonic() - start < 5:
        replies = saved_replies(root)
        counts = list(map(len, server.streams))
        expected = [(project, [("user", prompt), ("assistant", "word " * count)])
                    for prompt, count in zip(("a", "b"), counts, strict=True)]
        if len(set(counts)) == 2 and replies and sorted(replies, key=lambda row: row[1]) == expected:
            return sorted(counts)
        time.sleep(0.05)
    raise RuntimeError(f"Missing or misrouted replies for {server.stream_project}, chunks {counts}")


def stage_samples(data, windows):
    # Include the log through the switches so a render finishing just after
    # the final matching strip can still be associated with the last edit.
    rows = []
    for line in data.splitlines():
        if not line.startswith(b"qt-phases-us "):
            continue
        first, last, extract, render, returned = map(int, line.split()[1:])
        if windows[0][0] <= first <= windows[-1][1]:
            rows.append((first, last, extract, render, returned))
    if len(rows) != len(windows):
        raise RuntimeError(f"Expected {len(windows)} key frames, got {len(rows)}")
    durations = []
    for (start, visible), row in zip(windows, rows, strict=True):
        stamps = (start, *row)
        if stamps != tuple(sorted(stamps)) or row[3] > visible:
            raise RuntimeError("Input, render and pixel timestamps are out of order")
        # The observation may precede render_system return. Preserve the
        # signed residual instead of attributing it to GPU execution.
        durations.append([(b - a) / 1000 for a, b in zip(stamps, (*row, visible))])
    names = ("dispatch", "main", "handoff", "prepare", "render", "residual")
    return [dict(zip(names, values, strict=True)) for values in durations]


def stage_timings(data, windows, summary, actions=("insert", "delete")):
    samples = stage_samples(data, windows)
    names = ("dispatch", "main", "handoff", "prepare", "render", "residual")
    out = {}
    for name, action_samples in zip(actions, (samples[4::2], samples[5::2]), strict=True):
        out[name] = {
            label: summary([s[label] for s in action_samples]) for label in names
        }
        # One actual slow edit, distinct from the independent stage p95s.
        slow = sorted(action_samples, key=lambda sample: sum(sample.values()))[
            math.ceil(len(action_samples) * 0.95) - 1
        ]
        out[name]["at_p95"] = {label: slow[label] for label in names}
    return out


def render_timings(data, windows, *, vulkan=False):
    """Use Last as the frame identity across Bevy's pipelined schedules."""
    if len(windows) < 6 or len(windows) % 2:
        raise RuntimeError("Expected warmups and complete insert/delete pairs")
    phases, graphs, presents = [], {}, []
    for line in data.splitlines():
        if line.startswith(b"qt-phases-us "):
            row = tuple(map(int, line.split()[1:]))
            if windows[0][0] <= row[0] <= windows[-1][1]:
                phases.append(row)
        elif line.startswith(b"qt-graph-us "):
            last, *bounds = map(int, line.split()[1:])
            graphs.setdefault(last, []).append(bounds)
        elif vulkan and line.startswith(b"qt-vk-present-us "):
            begin, end, result, count = map(int, line.split()[1:])
            if begin > end:
                raise RuntimeError("Reversed Vulkan presentation")
            presents.append((begin, end, result, count))
    if len(phases) != len(windows):
        raise RuntimeError("Missing or ambiguous key frames")
    rows = []
    previous = -1
    for (start, visible), (first, last, extract, render, returned) in zip(windows, phases, strict=True):
        if start <= previous or len(graphs.get(last, [])) != 1:
            raise RuntimeError("Overlapping edits or missing/ambiguous render graph")
        previous = visible
        before, after, submit, finish = graphs[last][0]
        stamps = (start, first, last, extract, before, after, render, submit, finish, returned)
        if stamps != tuple(sorted(stamps)) or render > visible:
            raise RuntimeError("Render boundaries outside the matching key frame")
        if vulkan:
            # Prior work can overlap input, but this render system executes
            # serially. Match the call to its CPU interval, never a nearby key.
            calls = [call for call in presents if render <= call[0] <= returned]
            if len(calls) != 1:
                raise RuntimeError("Expected exactly one Vulkan presentation for the edit")
            begin, end, result, count = calls[0]
            if not finish <= begin <= visible or end > returned or result != 0 or count != 1:
                raise RuntimeError("Invalid Vulkan presentation for the edit")
            stamps = (*stamps[:-1], begin, end, returned)
        # The X server can expose pixels before the CPU render system returns.
        rows.append([b - a for a, b in zip(stamps, (*stamps[1:], visible), strict=True)])

    columns = ("dispatch", "main", "handoff", "before_windows", "windows",
               "after_windows", "graph", "submit", "finish", "residual")

    if vulkan:
        columns = (*columns[:-2], "before_present", "present", "after_present", "residual")

    def report(samples):
        slow = sorted(samples, key=sum)[math.ceil(len(samples) * .95) - 1]
        return {
            **{name: summary([row[i] / 1000 for row in samples])
               for i, name in enumerate(columns)},
            "total": summary([sum(row) / 1000 for row in samples]),
            "at_p95": dict(zip(columns, [v / 1000 for v in slow], strict=True)),
        }

    return dict(samples_us=rows, columns=columns, warmups=4,
                prior_observations=pending_observations(data, windows),
                insert_ms=report(rows[4::2]), delete_ms=report(rows[5::2]))


def summary(values):
    return {
        "n": len(values),
        "median": round(statistics.median(values), 2),
        "p95": round(sorted(values)[math.ceil(len(values) * 0.95) - 1], 2),
        "maximum": round(max(values), 2),
    }


def switch_timings(data, intervals):
    """Pair each observed switch with its successful synchronous activation."""
    commits = [tuple(map(int, line.split()[1:])) for line in data.splitlines()
               if line.startswith(b"qt-project-us ")]
    if len(commits) != len(intervals):
        raise RuntimeError(f"Expected {len(intervals)} cached switches, got {len(commits)}")
    if len(intervals) < 6 or len(intervals) % 2:
        raise RuntimeError("Expected warmups and complete forward/back pairs")
    frames = [tuple(map(int, line.split()[1:])) for line in data.splitlines()
              if line.startswith(b"qt-phases-us ")]
    samples = []
    previous = -1
    for (start, visible), (enter, active) in zip(intervals, commits, strict=True):
        if start <= previous:
            raise RuntimeError("Switch windows overlap or repeat")
        previous = visible
        if not start <= enter <= active <= visible:
            raise RuntimeError("Project activation outside its observed switch")
        # A modifier can precede its arrow in a separate schedule. Pick
        # only the key frame that actually installed the destination.
        matching = [row for row in frames if row[0] <= enter <= active <= row[1]]
        if len(matching) != 1:
            raise RuntimeError("Missing or ambiguous activation frame")
        first, last, extract, render, returned = matching[0]
        if not start <= first <= enter or not last <= extract <= render <= returned or render > visible:
            raise RuntimeError("Switch frame and observed pixels are out of order")
        # A pixel may be sampled before render_system returns. Retain that
        # signed residual, as in the editor timing path.
        stamps = (start, first, enter, active, last, extract, render, returned, visible)
        samples.append([b - a for a, b in zip(stamps, stamps[1:])])

    # Preserve the exact stages for each observed end-to-end p95. Summing
    # separate stage percentiles would combine different key presses.
    stages = ("dispatch", "before_navigation", "navigation", "after_navigation",
              "handoff", "prepare", "render", "residual")

    def report(rows):
        ordered = sorted(rows, key=sum)
        slow = ordered[math.ceil(len(ordered) * .95) - 1]
        return {
            **{name: summary([row[i] / 1000 for row in rows])
               for i, name in enumerate(stages)},
            "total": summary([sum(row) / 1000 for row in rows]),
            "at_p95": dict(zip(stages, [v / 1000 for v in slow], strict=True)),
        }

    return dict(all_ms=report(samples[4:]), forward_ms=report(samples[4::2]),
                back_ms=report(samples[5::2]), warmups=4, columns=stages,
                samples_us=samples)


def pending_observations(data, windows):
    # Include render returns after the timing window. Only count earlier
    # schedules which had reached Last by injection, not GPU queue depth.
    render = [tuple(map(int, line.split()[1:])) for line in data.splitlines()
              if line.startswith(b"qt-render-us ")]
    if not render:
        raise RuntimeError("Missing render diagnostics")
    keys = [tuple(map(int, line.split()[1:])) for line in data.splitlines()
            if line.startswith(b"qt-phases-us ")]
    if any(not last <= extract <= entry <= returned for last, extract, entry, returned in render):
        raise RuntimeError("Invalid render timeline")
    schedules = {last: (extract, entry) for last, extract, entry, _ in render}
    if len(schedules) != len(render):
        raise RuntimeError("Duplicate render diagnostics")
    observations = []
    for start, visible in windows:
        matches = [(last, extract, entry) for first, last, extract, entry, _ in keys
                   if start <= first <= visible]
        if len(matches) != 1:
            raise RuntimeError("Missing or ambiguous key frame for edit")
        own, extract, entry = matches[0]
        if schedules.get(own) != (extract, entry):
            raise RuntimeError("Missing or inconsistent render trace for edit")
        # Earlier work may also enter Last between injection and the
        # input frame. Count those schedules at handoff separately.
        earlier = [end for last, _, _, end in render if last < own]
        observations.append(dict(
            at_input=sum(last <= start < end for last, _, _, end in render),
            at_handoff=sum(end > own for end in earlier),
            prior_remaining_ms=max(0, max(earlier, default=0) - own) / 1000,
        ))
    return observations


def pending_frames(data, typing, windows):
    origins = Counter(line.split(b" ", 2)[2].decode() for line in typing.splitlines()
                      if line.startswith(b"qt-repaint "))
    if not origins:
        raise RuntimeError("Missing repaint diagnostics")
    groups = {}
    for row, (start, visible) in zip(pending_observations(data, windows[4:]), windows[4:], strict=True):
        groups.setdefault(row["at_input"], []).append((visible - start) / 1000)
    return dict(by_prior_frames={n: summary(ms) for n, ms in groups.items()},
                previous_pass_repaint_sources=dict(origins))


def measure(ui, refs, root, server, count, *, local=False, inference=None):
    sample, first, second, inserted = refs

    windows = []
    switches = []
    resident = []
    intermediate_edits = 0

    def timed(key, before, expected, modifier=None):
        if server.pending:
            status = Path(f"/proc/{server.app_pid}/status").read_text()
            resident.append(next(int(line.split()[1]) for line in status.splitlines()
                                 if line.startswith("VmRSS:")))
        time.sleep(0.13)
        if sample() != before:
            raise RuntimeError(f"Wrong source pixels before {key}")
        nonlocal intermediate_edits
        start = ui.key(key, modifier)
        intermediate = False
        while (pixels := sample()) != expected:
            if pixels != before:
                intermediate = True
            if time.monotonic() - start > 2:
                raise RuntimeError(f"Missing expected pixels after {key}")
            time.sleep(0.002)
        visible = time.monotonic()
        if modifier is None and intermediate:
            intermediate_edits += 1
        intervals = windows if modifier is None else switches
        intervals.append((int(start * 1e6), int(visible * 1e6)))
        return (visible - start) * 1000

    log = root / "qt.log"
    offset = log.stat().st_size
    start = time.monotonic()
    typing, restore, switch = [], [], []
    for _ in range(count + 2):
        typing.append(timed("w", first, inserted))
        restore.append(timed("BackSpace", inserted, first))
    typing_end = time.monotonic()
    typing_offset = log.stat().st_size
    if inference is not None:
        at_switch = inference.read_text().count("generated ")
    for _ in range(count + 2):
        switch.append(timed("Right", first, second, "Alt_L"))
        switch.append(timed("Left", second, first, "Alt_L"))
    end = time.monotonic()
    if local:
        (root / "qt/check-index").touch()
    counts = [sum(start <= t <= end for t in ticks) for ticks in server.streams]
    if len(counts) != server.expected_streams:
        raise RuntimeError(
            f"Expected {server.expected_streams} streams, saw {len(counts)}"
        )
    if any(n < (end - start) * 15 for n in counts):
        raise RuntimeError("Assistant stream stalled or finished early")
    data = log.read_bytes()
    frames = [
        int(line.split()[3]) / 1000
        for line in data[offset:typing_offset].splitlines()
        if line.startswith(b"qt-frame-us ")
    ]
    overlap = {}
    if local:
        spans = [
            tuple(int(field) / 1e6 for field in line.split()[3:])
            for line in data.splitlines() if line.startswith(b"qt-workload generated ")
        ]
        typing_count = sum(start <= a < b <= typing_end for a, b in spans)
        switching_count = sum(typing_end <= a < b <= end for a, b in spans)
        if not typing_count or not switching_count:
            raise RuntimeError(
                "No full desktop CPU generation during typing or switching "
                f"(typing={typing_count}, switching={switching_count}, "
                f"completed={len(spans)}, longest={max((b-a for a,b in spans), default=0):.2f}s)"
            )
        def concurrent(intervals):
            # Skip the two warmup pairs and count only complete input-to-pixel
            # intervals inside a generation already reported by the desktop.
            return sum(
                any(a <= press / 1e6 and visible / 1e6 <= b for a, b in spans)
                for press, visible in intervals[4:]
            )

        edit_overlap, switch_overlap = concurrent(windows), concurrent(switches)
        if not edit_overlap or not switch_overlap:
            raise RuntimeError("No measured edit or switch inside a completed generation")
        overlap = dict(
            edits_inside_generation=edit_overlap,
            switches_inside_generation=switch_overlap,
            typing_generations=typing_count,
            switching_generations=switching_count,
            generations=typing_count + switching_count,
        )
    if server.pending:
        overlap["pending_frames"] = pending_frames(data[offset:], data[offset:typing_offset], windows)
        # Count Bevy render-system returns, not GPU completions or display refreshes.
        returns = [int(line.split()[-1]) / 1e6 for line in data[offset:].splitlines()
                   if line.startswith(b"qt-render-us ")]
        overlap["resources"] = dict(
            rss_kib_before_inputs=resident.copy(),
            intermediate_edit_frames_observed=intermediate_edits,
            sampled_edits=len(windows),
            typing_render_returns=sum(start <= t < typing_end for t in returns),
            switching_render_returns=sum(typing_end <= t < end for t in returns),
            typing_seconds=round(typing_end - start, 3),
            switching_seconds=round(end - typing_end, 3),
        )
    if inference is not None:
        overlap["generations_at_switch"] = at_switch
        overlap["generations_after_switch"] = inference.read_text().count("generated ")
    phases = {}
    if frames:
        phases = stage_timings(data[offset:], windows, summary)
    edits = [
        int(line.split()[3]) / 1000
        for line in data[offset:].splitlines()
        if line.startswith(b"qt editor widget ")
    ]
    if len(edits) != 2 * (count + 2):
        raise RuntimeError(
            f"Expected {2 * (count + 2)} editor changes, got {len(edits)}"
        )
    if getattr(server, "render_trace", False):
        layer = getattr(server, "present_layer", None)
        overlap["render_trace"] = render_timings(data[offset:], windows, vulkan=bool(layer))
        if layer:
            chains = [tuple(map(int, line.split()[1:])) for line in data.splitlines()
                      if line.startswith(b"qt-vk-swapchain ")]
            if len(set(chains)) != 1:
                raise RuntimeError(f"Missing or changing Vulkan swapchain parameters: {chains}")
            mode, minimum = chains[0]
            overlap["present_layer"] = dict(layer, vk_present_mode=mode,
                                            min_image_count=minimum, creations=len(chains))
    # A no-op save cannot detect a lost shortcut. Require a real disk
    # transition both ways, outside the measured typing window.
    original = server.original
    path = root / "project-first/article.md"
    if path.read_bytes() != original:
        raise RuntimeError("Unexpected disk edit before Save")
    prefix = 2 if server.formatted and original.startswith(b"# ") else 0
    for key, before, after, expected in [
        ("w", first, inserted, original[:prefix] + b"w" + original[prefix:]),
        ("BackSpace", inserted, first, original),
    ]:
        timed(key, before, after)
        ui.key("s", "Control_L")
        deadline = time.monotonic() + 3
        while path.read_bytes() != expected:
            if time.monotonic() >= deadline:
                raise RuntimeError(
                    f"Quick Save did not persist the expected bytes after {key}"
                )
            time.sleep(0.01)
        if sample() != after:
            raise RuntimeError("Quick Save unexpectedly edited the document")
    if getattr(server, "switch_trace", False):
        # Include the final switch render return, which can lag the pixels.
        overlap["switch_trace"] = switch_timings(log.read_bytes()[typing_offset:], switches)
    return {
        **overlap,
        **(
            {
                "typing_frames_per_second": round(
                    len(frames) / (typing_end - start), 2
                ),
                "schedule_ms": summary(frames),
                "edit_stages_ms": phases,
            }
            if frames
            else {}
        ),
        "insert_ms": summary(typing[2:]),
        "delete_ms": summary(restore[2:]),
        "switch_ms": summary(switch[4:]),
        "widget_ms": summary(edits[4::2]),
        "edits": len(edits),
        "verified_saves": 2,
        "switches": len(switch),
        "stream_deltas": counts,
        "elapsed": round(end - start, 2),
    }


def in_process(ui, refs, root, server, count, benchmark):
    """Start the desktop's own model and index workers after warming both tabs."""
    log = root / "qt.log"
    home = root / "qt"

    def progress():
        rows = [line.removeprefix("qt-workload ")
                for line in log.read_text(errors="replace").splitlines()
                if line.startswith("qt-workload ")]
        for row in rows:
            if row.startswith("error "):
                raise RuntimeError(row)
        return rows

    def wait(marker, seconds=30):
        deadline = time.monotonic() + seconds
        while not any(row == marker or row.startswith(marker + " ") for row in progress()):
            if time.monotonic() >= deadline:
                raise RuntimeError(f"Desktop workload timed out awaiting {marker}")
            time.sleep(0.1)

    (home / "start-inference").touch()
    wait("generated 1")
    (home / "start-index").touch()
    wait("indexing")
    time.sleep(1)
    result = benchmark(ui, refs, root, server, count, local=True)
    if "overlapping" not in progress() and any(
        row.startswith("indexed ") for row in progress()
    ):
        raise RuntimeError("Desktop index ended before the final sample")
    wait("overlapping", seconds=3)
    (home / "stop-inference").touch()
    wait("stopped")
    result["completed_streams"] = finish_streams(ui, refs, root, server)
    wait("indexed 1200", seconds=125)
    return dict(result, indexed=1200, in_process=True)


def combined(ui, refs, root, server, args):
    index = root / "index-project"
    index.mkdir()
    home = root / "index-home"
    home.mkdir()
    for i in range(1200):
        (index / f"item{i}.rs").write_text(
            "".join(
                f"pub fn transform_{i}_{j}(input: i64) -> i64 {{ input.saturating_add({j}) }}\n"
                for j in range(48)
            )
        )
    if args.in_process:
        return in_process(ui, refs, root, server, args.count, measure_peek if args.peek else measure)
    worker = args.binary.resolve().parent / "examples/editor_load"
    env = {"HOME": str(root), "PATH": os.environ["PATH"]}
    inference = root / "inference.log"
    scan = root / "index.log"
    with (
        inference.open("wb") as out,
        scan.open("wb") as progress,
        child(
            [worker, "infer", args.model.resolve()], env=env, cwd=root, stdout=out
        ) as model,
    ):
        start = time.monotonic()
        while "generated " not in inference.read_text():
            if model.poll() is not None or time.monotonic() - start > 30:
                raise RuntimeError("No local inference output")
            time.sleep(0.1)
        with child(
            [worker, "index", index, home], env=env, cwd=root, stdout=progress
        ) as load:
            time.sleep(1)
            if scan.read_text().strip() != "ready" or load.poll() is not None:
                raise RuntimeError("Index did not start")
            before = inference.read_text().count("generated ")
            result = measure(ui, refs, root, server, args.count, inference=inference)
            at_switch = result.pop("generations_at_switch")
            after = result.pop("generations_after_switch")
            if args.switch_trace:
                if not before < at_switch < after:
                    raise RuntimeError("Expected local generation progress in both measurement phases")
                result.update(typing_completions=at_switch - before,
                              switching_completions=after - at_switch)
            if model.poll() is not None or after <= before:
                raise RuntimeError("Inference stalled or ended during measurement")
            if load.poll() is not None or "indexed " in scan.read_text():
                raise RuntimeError("Index ended before final sample")
            model.terminate()
            model.wait(timeout=5)
            result["completed_streams"] = finish_streams(ui, refs, root, server)
            if (
                load.wait(timeout=125) != 0
                or "indexed 1200" not in scan.read_text().splitlines()
            ):
                raise RuntimeError(f"Index scan failed: {scan.read_text()}")
            return dict(result, generations=after - before, indexed=1200)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("--driver", choices=("nvidia", "lvp"),
                        help="Require and verify the selected Vulkan driver")
    parser.add_argument("--streams", action="store_true")
    parser.add_argument("--switch-trace", action="store_true",
                        help="Require successful cached project activation timings for each switch")
    parser.add_argument("--formatted", action="store_true", help="Measure the writer page instead of Markdown source")
    parser.add_argument("--peek", action="store_true",
                        help="Time keyboard previews of two streams in another project")
    parser.add_argument(
        "--trace",
        action="store_true",
        help="Trace typing from injection through rendering",
    )
    parser.add_argument(
        "--serial", action="store_true", help="Trace without pipelined rendering"
    )
    parser.add_argument(
        "--present",
        choices=PRESENT,
        help="Check the requested primary surface mode during a Linux trace",
    )
    parser.add_argument("--window-samples", type=int, choices=(1, 4),
                        help="Override and verify the window camera MSAA sample count")
    parser.add_argument("--pending", action="store_true",
                        help="Group typing by earlier frames awaiting render return")
    parser.add_argument("--wayland", action="store_true",
                        help="Use a native Wayland client inside private 60 Hz Sway")
    parser.add_argument("--vulkan-trace", action="store_true",
                        help="Time vkQueuePresentKHR via a temporary Linux Vulkan layer (requires cc and Vulkan headers)")
    parser.add_argument("--render-trace", action="store_true",
                        help="Trace render handoff graph records")
    parser.add_argument("--hz", type=int, choices=(60, 120), default=60)
    parser.add_argument("--count", type=int, choices=range(2, 41), default=20)
    parser.add_argument(
        "--model",
        type=Path,
        help="Add CPU inference and indexing via the editor_load example",
    )
    parser.add_argument(
        "--in-process", action="store_true",
        help="Run index and CPU generation inside an editor-load-probe build",
    )
    parser.add_argument(
        "--viewport", action="store_true",
        help="Use the experimental paragraph viewport in an editor-load-probe build",
    )
    parser.add_argument(
        "--mixed-prose", action="store_true",
        help="Use the E5.66 mixed Hebrew, Arabic and Latin Markdown fixture",
    )
    parser.add_argument(
        "--manuscript", action="store_true",
        help="Use the realistic formatted manuscript fixture",
    )
    args = parser.parse_args()
    if args.wayland and args.hz != 60:
        parser.error("The private Wayland compositor uses a 60 Hz outer display")
    if args.vulkan_trace and (not args.render_trace or args.peek):
        parser.error("--vulkan-trace requires --render-trace and the editing workload")
    if args.render_trace and not (args.trace and args.pending):
        parser.error("--render-trace requires --trace and --pending")
    if args.manuscript and not args.formatted:
        parser.error("--manuscript requires --formatted")
    if args.manuscript and args.mixed_prose:
        parser.error("--manuscript is mutually exclusive with --mixed-prose")
    if args.peek and (not args.streams or (args.model and not args.in_process)):
        parser.error("--peek requires --streams and uses --in-process for model load")
    if args.formatted and (args.peek or args.viewport):
        parser.error("--formatted is for the normal writer typing workload")
    if args.viewport:
        with args.binary.open("rb") as binary, mmap.mmap(
            binary.fileno(), 0, access=mmap.ACCESS_READ
        ) as image:
            if image.find(b"QT_EDITOR_VIEWPORT") < 0:
                parser.error("--viewport requires an editor-load-probe binary")
        if len(article(args.mixed_prose)) > 512 * 1024:
            parser.error("The editor workload exceeds the viewport probe limit")
    if args.in_process and not (args.trace and args.model):
        parser.error("--in-process requires --model, --streams and --trace")
    if args.model and not args.streams:
        parser.error("--model requires --streams for the combined load test")
    if args.switch_trace and (not args.trace or args.peek):
        parser.error("--switch-trace requires --trace on the typing workload")
    if args.pending and (not args.trace or args.peek):
        parser.error("--pending requires --trace on the typing workload")
    if args.serial and not args.trace:
        parser.error("--serial requires --trace")
    if args.present and not args.trace:
        parser.error("--present requires --trace")
    if args.window_samples is not None and not args.trace:
        parser.error("--window-samples requires --trace")
    environment = trace_environment(args.binary) if args.trace else {}
    if args.trace and args.model:
        environment["model_sha256"] = fingerprint(args.model)
        if not args.in_process:
            environment["worker_sha256"] = fingerprint(
                args.binary.resolve().parent / "examples/editor_load"
            )
    icd = (
        Path(f"/usr/share/vulkan/icd.d/{args.driver}_icd.json").resolve(strict=True)
        if args.driver else None
    )
    driver_receipt = {}
    with desktop(
        args.binary.resolve(), args.hz, args.trace, args.serial,
        args.present, args.window_samples, args.model if args.in_process else None,
        viewport=args.viewport, mixed_prose=args.mixed_prose, manuscript=args.manuscript, pending=args.pending,
        software_icd=icd, render_trace=args.render_trace, wayland=args.wayland, vulkan_trace=args.vulkan_trace,
    ) as (
        ui,
        display,
        server,
        root,
    ):
        try:
            if icd:
                driver_receipt = verify_driver(args.driver, icd, server.app_pid)
                driver_receipt["binary_sha256"] = fingerprint(args.binary)
            server.switch_trace = args.switch_trace
            server.formatted = args.formatted
            server.expected_streams = 2 if args.streams else 0
            refs = prepare_peek(ui, server) if args.peek else prepare(ui, args.streams, server)
            # Exclude the blinking caret, stream panel and project chrome.
            if args.window_samples is not None:
                text_hash = hashlib.sha256(ui.pixels(366, 222, 495, 440)).hexdigest()
            result = (
                combined(ui, refs, root, server, args)
                if args.model
                else (measure_peek if args.peek else measure)(ui, refs, root, server, args.count)
            )
            if args.trace:
                if args.pending:
                    adapters = [line.removeprefix("qt-adapter ")
                                for line in (root / "qt.log").read_text(errors="replace").splitlines()
                                if line.startswith("qt-adapter ")]
                    if len(adapters) != 1:
                        raise RuntimeError("Missing or ambiguous render adapter")
                    environment["adapter"] = adapters[0]
                result["environment"] = environment
            if args.trace and not args.peek and "schedule_ms" not in result:
                raise RuntimeError("Missing QT_FRAME_TIMINGS samples")
            if args.streams and not args.model:
                result["completed_streams"] = finish_streams(ui, refs, root, server)
            if args.window_samples is not None:
                result.update(window_samples=args.window_samples, editor_pixels=text_hash)
            if args.mixed_prose:
                result.update(mixed_prose=True, article_bytes=len(server.original),
                              article_sha256=hashlib.sha256(server.original).hexdigest())
            if args.manuscript:
                result.update(manuscript=True, article_bytes=len(server.original),
                              article_sha256=hashlib.sha256(server.original).hexdigest())
            if args.wayland:
                result["display"] = "native-wayland-sway-pixman-xvfb"
            result["formatted"] = args.formatted
            result.update(driver_receipt)
            if args.viewport:
                result["viewport"] = True
            if args.present:
                result["presentation_request"] = args.present
            print(json.dumps(dict(hz=args.hz, serial=args.serial, **result)))
        except Exception:
            print((root / "qt.log").read_text(errors="replace")[-550:])
            raise
