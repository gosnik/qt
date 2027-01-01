#!/usr/bin/env python3
"""Measure the complete CLI provider path with a known, locally built fixture."""
import argparse
import json
import math
import os
from pathlib import Path
import shutil
import sys
from statistics import median
import subprocess
from tempfile import TemporaryDirectory
from time import perf_counter_ns

root = Path(__file__).resolve().parents[1]
target = Path(os.environ.get("CARGO_TARGET_DIR", root / "target")).resolve()
cli = target / "debug/qt-cli"
component = target / "wasm32-unknown-unknown/debug/qt_kinematics_wasm.wasm"
parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("--samples", type=int, default=30)
parser.add_argument("--rss", action="store_true",
                    help="also sample peak resident memory separately with Linux GNU time")
args = parser.parse_args()
if args.rss and (sys.platform != "linux" or not Path("/usr/bin/time").is_file()):
    parser.error("--rss needs Linux with GNU time installed at /usr/bin/time")
if args.samples < 20:
    parser.error("use at least 20 samples for p95")

with TemporaryDirectory() as base:
    folder = Path(base)
    project = folder / "project"
    project.mkdir()
    env = dict(os.environ, QT_CODING_AGENT_DIR=str(folder / "home"))
    env.pop("QT_SAFE_MODE", None)

    def qt(*arguments):
        return subprocess.check_output([cli, "workbench", *arguments], cwd=project, env=env).strip()

    fixture = folder / "kinematics"
    shutil.copytree(root / "examples/providers/kinematics", fixture)
    providers = fixture / "providers"
    providers.mkdir()
    subprocess.run(["cc", "-std=c11", "-fPIC", "-shared", "-I", root / "sdk/native",
                    root / "examples/providers/native/planar_2link/planar_2link.c",
                    "-lm", "-o", providers / "arm.so"], check=True)
    qt("componentize", component, providers / "arm.wasm")
    archive = folder / "fixture.wspkg"
    digest = qt("pack", fixture, archive).decode()
    qt("install", archive, digest)
    qt("enable", digest)
    request = '{"lengths":[2,3],"angles":[0,1.5707963267948966]}'
    invocation = ("invoke", "example.kinematics.forward", request)

    def validate(result):
        point = json.loads(result)
        if not (abs(point["x"] - 2) < 1e-12 and abs(point["y"] - 3) < 1e-12):
            raise ValueError(f"incorrect provider reply: {point}")

    for backend in ["wasm", "--trust-native"]:
        qt("select", digest, backend, "compute.kinematics")
        times = []
        for _ in range(args.samples + 1):
            start = perf_counter_ns()
            result = qt(*invocation)
            times.append((perf_counter_ns() - start) / 1e6)
            validate(result)
        first, *rest = times
        p95 = sorted(rest)[math.ceil(len(rest) * 0.95) - 1]
        print(f"{backend} first {first:.2f} ms, n={len(rest)}, median {median(rest):.2f} ms, "
              f"p95 {p95:.2f} ms, request {len(request)} B, result {len(result)} B")

        if args.rss:
            # Linux ru_maxrss is a high-water mark, not a sum across processes.
            record = folder / "rss.txt"
            peaks = []
            for _ in range(args.samples):
                result = subprocess.check_output(
                    ["/usr/bin/time", "-f", "%M", "-o", record, cli, "workbench", *invocation],
                    cwd=project, env=env)
                validate(result)
                peaks.append(int(record.read_text().strip()))
            p95 = sorted(peaks)[math.ceil(len(peaks) * 0.95) - 1]
            print(f"{backend} peak RSS n={len(peaks)}, median {median(peaks):.0f} KiB, "
                  f"p95 {p95} KiB")
