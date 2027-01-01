#!/usr/bin/env python3
"""Measure input-free rendering and process CPU on a private editor desktop."""

import argparse
import json
from pathlib import Path
import os
import runpy
import time

editor = runpy.run_path(str(Path(__file__).with_name("measure-editor.py")))


def cpu_seconds(pid):
    # The parenthesized command can contain spaces and parentheses.
    fields = Path(f"/proc/{pid}/stat").read_text().rsplit(")", 1)[1].split()
    return (int(fields[11]) + int(fields[12])) / os.sysconf("SC_CLK_TCK")


def interval(pid, sample):
    before = sample()
    start = time.monotonic()
    cpu = cpu_seconds(pid)
    time.sleep(6)
    cpu_delta = cpu_seconds(pid) - cpu
    end = time.monotonic()
    if sample() != before:
        raise RuntimeError("Editor text changed during input-free interval")
    return dict(start=start, end=end, cpu_seconds=round(cpu_delta, 3))


def main(binary):
    binary = binary.resolve(strict=True)
    icd = Path("/usr/share/vulkan/icd.d/nvidia_icd.json").resolve(strict=True)
    with editor["desktop"](
        binary, 60, trace=True, pending=True, mixed_prose=True, software_icd=icd
    ) as (ui, _, server, root):
        driver = editor["verify_driver"]("nvidia", icd, server.app_pid)
        server.formatted = True
        server.expected_streams = 2
        refs = editor["prepare"](ui, True, server)
        sample, first, _, _ = refs
        if sample() != first:
            raise RuntimeError("Prepared document did not return to its first text")
        time.sleep(3)
        live = interval(server.app_pid, sample)
        counts = [sum(live["start"] <= tick < live["end"] for tick in ticks)
                  for ticks in server.streams]
        if len(counts) != 2 or not all(counts):
            raise RuntimeError("Both streams must advance during the live interval")
        live["stream_events"] = counts
        replies = editor["finish_streams"](ui, refs, root, server)
        time.sleep(3)
        idle = interval(server.app_pid, sample)
        trace = (root / "qt.log").read_bytes().splitlines()
        returns = [int(line.split()[-1]) / 1e6 for line in trace
                   if line.startswith(b"qt-render-us ")]
        if not returns:
            raise RuntimeError("Missing render-return diagnostics")
        for measured in (live, idle):
            start, end = measured.pop("start"), measured.pop("end")
            measured["elapsed_seconds"] = round(end - start, 3)
            measured["render_returns"] = sum(start <= t < end for t in returns)
        return dict(binary_sha256=editor["fingerprint"](binary), **driver,
                    live=live, idle=idle, completed_streams=replies)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    print(json.dumps(main(parser.parse_args().binary)))
