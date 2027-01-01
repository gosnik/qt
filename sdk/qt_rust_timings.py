"""Paired Rust editor timings on the private check-editor-unsaved-rust desktop."""

import json
import runpy
import time
from pathlib import Path

editor = runpy.run_path(str(Path(__file__).with_name("measure-editor.py")))


def _trace(log, pressed, observed):
    # qt-phases-us starts with the schedule timestamp and ends with render
    # return. A previous frame can finish after this key was pressed.
    rows = []
    first, last = int(pressed * 1e6), int(observed * 1e6)
    for raw in log.read_bytes().splitlines():
        parts = raw.split()
        if len(parts) < 2 or parts[0] not in {b"qt-repaint", b"qt-document-us", b"qt-phases-us"}:
            continue
        if parts[0] == b"qt-phases-us" and len(parts) != 6:
            continue
        try:
            start = int(parts[1])
            stamp = int(parts[-1]) if parts[0] == b"qt-phases-us" else start
        except ValueError:
            continue
        if start and first <= start <= stamp <= last:
            rows.append((parts[0].decode(), (stamp - first) / 1000))
    return rows


def _commits(data, windows):
    markers = [int(line.split()[1]) for line in data.splitlines()
               if line.startswith(b"qt-document-us ")]
    if len(markers) != len(windows):
        raise RuntimeError(f"Expected {len(windows)} document updates, saw {len(markers)}")
    schedules = [tuple(map(int, line.split()[1:3])) for line in data.splitlines()
                 if line.startswith(b"qt-phases-us ")]
    delays = []
    previous = -1
    for index, ((press, seen), marker) in enumerate(zip(windows, markers), 1):
        if not previous < press <= marker <= seen:
            raise RuntimeError(f"Document update outside key-to-pixel interval {index}")
        if sum(press <= first <= marker <= last <= seen for first, last in schedules) != 1:
            raise RuntimeError(f"Cannot associate document change with input schedule {index}")
        delays.append((marker - press) / 1000)
        previous = seen
    return delays


def observe(sample, old, expected, pressed, key, index, out, server, log=None):
    first_miss = None
    while True:
        pixels = sample()
        observed = time.monotonic()
        elapsed = observed - pressed
        if elapsed <= 2:
            if pixels == expected:
                return observed
        else:
            # Keep the same key outstanding. Never retry it or add a late
            # observation to the successful distribution.
            state = "expected" if pixels == expected else "unchanged" if pixels == old else "other"
            snapshot = dict(elapsed_ms=round(elapsed * 1000, 3), pixels=state,
                            stream_events=[len(s) for s in server.streams])
            if first_miss is None:
                first_miss = snapshot
            if pixels == expected or elapsed >= 5:
                outcome = "late" if pixels == expected else "unresolved"
                report = dict(key=key, trial=index, pressed_us=int(pressed * 1e6),
                              outcome=outcome, first_over_limit=first_miss, final=snapshot,
                              trace_from_press=_trace(log, pressed, observed) if log else [])
                (out / "edit-timeout.json").write_text(json.dumps(report, indent=2) + "\n")
                raise RuntimeError(f"{key} exceeded two seconds ({outcome}), see edit-timeout.json")
        time.sleep(.002)


def measure(ui, root, server, out, trace_edits=False):
    # The final draft check validates the exact text. Use the shift of the
    # trailing punctuation for timing so caret blinking cannot end a trial.
    def sample():
        return ui.pixels(382, 782, 16, 16)

    time.sleep(.25)
    before = sample()
    ui.key("w")
    time.sleep(.35)
    inserted = sample()
    ui.key("BackSpace")
    time.sleep(.35)
    if inserted == before or sample() != before:
        raise RuntimeError("Cannot distinguish insert and delete at the Rust call")

    log = root / "qt.log"
    offset = log.stat().st_size
    start = time.monotonic()
    windows = []
    for _ in range(26):  # Two warm-up pairs and 24 measured pairs.
        for key, old, expected in (("w", before, inserted), ("BackSpace", inserted, before)):
            time.sleep(.13)
            if sample() != old:
                raise RuntimeError(f"Wrong punctuation before {key}")
            pressed = ui.key(key)
            visible = observe(sample, old, expected, pressed, key, len(windows) + 1, out, server, log)
            windows.append((int(pressed * 1e6), int(visible * 1e6)))
    end = time.monotonic()
    server.navigation_start = end
    counts = stream_counts(server, start, end)
    time.sleep(.25)  # Allow the final render call to return.
    data = log.read_bytes()[offset:]
    returns = [int(row.split()[-1]) / 1e6 for row in data.splitlines()
               if row.startswith(b"qt-render-us ")]
    elapsed = [(b - a) / 1000 for a, b in windows]
    summary = editor["summary"]
    result = dict(
        insert_ms=summary(elapsed[4::2]), delete_ms=summary(elapsed[5::2]),
        edit_ms_including_warmups=elapsed, typing_stream_events=counts,
        typing_seconds=round(end - start, 3),
        render_returns=sum(start <= t < end for t in returns),
        pending_frames=editor["pending_frames"](data, data, windows),
        stages_ms=editor["stage_timings"](data, windows, summary),
    )
    if trace_edits:
        commits = _commits(data, windows)
        result["edit_commit_ms_including_warmups"] = commits
        result["edit_commit_ms"] = summary(commits[4:])
        result["commit_to_observation_ms"] = summary([
            round(seen - commit, 3) for seen, commit in zip(elapsed[4:], commits[4:])
        ])
    return result


def stream_counts(server, start, end):
    intervals = [[t for t in stream if start <= t < end] for stream in server.streams]
    counts = list(map(len, intervals))
    if len(counts) != 2 or any(len(events) < 2 or end - events[-1] > 1
                               for events in intervals):
        raise RuntimeError(f"Expected two ongoing replies, saw {counts} events")
    return counts


def finish(root, server):
    counts = stream_counts(server, server.navigation_start, time.monotonic())
    return dict(navigation_stream_events=counts,
                completed_streams=editor["complete_replies"](root, server))
