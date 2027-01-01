#!/usr/bin/env python3
"""Reject unreliable editor switch traces before comparing latency."""
import runpy
from pathlib import Path

measure = runpy.run_path(str(Path(__file__).with_name("measure-editor.py")))
timings = measure["switch_timings"]


def check():
    # Four warmups, then a slow forward switch and an ordinary return.
    starts = [0, 100, 200, 300, 400, 700]
    windows = [(s, s + (200 if s == 400 else 90)) for s in starts]
    commits = [f"qt-project-us {s+10} {s+40}" for s in starts]
    frames = [f"qt-phases-us {s+5} {s+45} {s+50} {s+60} {s+95}" for s in starts]

    def trace(rows, spans, pulses):
        return timings("\n".join(rows + pulses).encode(), spans)

    result = trace(commits, windows, frames)
    assert result["warmups"] == 4
    assert result["all_ms"]["total"]["n"] == 2
    assert result["all_ms"]["total"]["p95"] == .2
    assert result["all_ms"]["at_p95"]["residual"] == .105
    assert result["forward_ms"]["at_p95"]["navigation"] == .03
    assert result["back_ms"]["at_p95"]["residual"] == -.005
    # A modifier may have a separate key frame ahead of activation.
    assert trace(commits, windows, frames + ["qt-phases-us 701 703 705 706 710"]) == result

    for label, rows, spans, pulses in [
        ("absent activation", commits[:-1], windows, frames),
        ("extra activation", commits + commits[:1], windows, frames),
        ("repeated window", commits, windows[:-1] + [windows[-2]], frames),
        ("overlap", commits, windows[:-1] + [(590, 790)], frames),
        ("reversed activation", commits[:-1] + ["qt-project-us 740 710"], windows, frames),
        ("mispaired activation", commits[::-1], windows, frames),
        ("missing frame", commits, windows, frames[:-1]),
        ("duplicate frame", commits, windows, frames + frames[:1]),
        ("render after pixels", commits, windows, frames[:-1] + ["qt-phases-us 705 745 750 791 795"]),
    ]:
        try:
            trace(rows, spans, pulses)
        except RuntimeError:
            continue
        raise AssertionError(f"Accepted {label}")


if __name__ == "__main__":
    check()
    print("Verified switch timing pairs and rejected nine invalid traces")
