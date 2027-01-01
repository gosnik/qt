#!/usr/bin/env python3
"""Validate paired preview captures against the reviewed Breakwater baseline."""
import argparse
from collections import defaultdict
import hashlib
import json
import math
from pathlib import Path
import statistics
import subprocess

BASE = Path(__file__).resolve().parents[1] / "docs/workspace-examples/draft-preview"


def reviewed_crop(path, scale):
    geometry = f"{200*scale}x{160*scale}+{1040*scale}+{200*scale}"
    pixels = subprocess.check_output(["convert", path, "-crop", geometry, "+repage",
                                      "-depth", "8", "BGRA:-"])
    return hashlib.sha256(pixels).hexdigest()


def stats(samples):
    return dict(n=len(samples), median=round(statistics.median(samples), 3),
                p95=round(sorted(samples)[math.ceil(len(samples) * .95) - 1], 3))


def report(root):
    runs = [json.loads(p.read_text()) | {"run": p.parent.name}
            for p in sorted(root.glob("*/samples.json"))]
    assert runs and not list(root.glob("*/timeout.json")), "Missing run or timeout"
    for key in ("binary", "fixture", "adapter", "package", "hz"):
        assert len({r[key] for r in runs}) == 1, key
    results = {}
    for scale in (1, 2):
        peers = {}
        for engine in ("egui", "vello"):
            group = [r for r in runs if r["scale"] == scale and r["backend"] == engine]
            if not group:
                continue
            expected = reviewed_crop(BASE / f"{engine}-{scale}x.png", scale)
            observations = defaultdict(list)
            views = {}
            warm_pixels = {}
            for run in group:
                assert run["samples"][0]["hash"] == expected, run["run"]
                if (root / run["run"] / "open.png").exists():
                    assert reviewed_crop(root / run["run"] / "open.png", scale) == expected
                assert reviewed_crop(root / run["run"] / "final.png", scale) == run["samples"][-1]["hash"]
                if engine == "vello":
                    assert run["gpu_us"], "GPU timestamps were unavailable"
                    observations["gpu_us"].extend(run["gpu_us"])
                for s in run["samples"]:
                    assert not s["timeout"]
                    op = s["action"].split("-")[0]
                    observations[op + "_ms"].append(s["settled_image_first_ms"])
                    observations[op + "_first_ms"].append(s["first_change_ms"])
                    state = s["trace"]
                    key = (run["run"].split("-")[1], s["action"])
                    geometry = tuple(state[k] for k in ("size", "width", "height", "cells", "dirty"))
                    views[key] = (geometry, float(state["scroll"]))
                    if op != "open":
                        view = (geometry, round(float(state["scroll"])))
                        assert warm_pixels.setdefault(view, s["hash"]) == s["hash"], (run["run"], key)
                    observations[op + "_peak_layout_us"].append(max(s["layout_us"], default=0))
                    for marker in s["vello"]:
                        fields = dict(kv.split("=", 1) for kv in marker.split()[1:])
                        if "target_bytes" in fields:
                            for k in ("target_bytes", "font_bytes"):
                                observations[k].append(int(fields[k]))
                            observations["hit"].append(int(fields["hit"] == "true"))
                            if fields["hit"] == "false":
                                observations["scene_us"].append(int(fields["scene_us"]))
                        if "queue_us" in fields:
                            assert fields["ok"] == "true"
                            observations["queue_us"].append(int(fields["queue_us"]))
                            if int(fields["init_us"]) > 0:
                                observations["init_us"].append(int(fields["init_us"]))
            peers[engine] = views
            summary = {key: stats(values) for key, values in observations.items()}
            for key in ("font_bytes", "target_bytes"):
                if key in observations:
                    summary[key]["max"] = max(observations[key])
            if observations["hit"]:
                summary["hit_rate"] = statistics.mean(observations["hit"])
            results[f"{scale}x-{engine}"] = summary
        if peers:
            assert peers["egui"].keys() == peers["vello"].keys(), "Unpaired runs"
            for k, (geometry, offset) in peers["egui"].items():
                other, scroll = peers["vello"][k]
                assert geometry == other and abs(offset - scroll) < 0.1, (k, offset, scroll)
    return dict(summary=results, runs=runs)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("root", type=Path)
    parser.add_argument("output", type=Path)
    args = parser.parse_args()
    data = report(args.root)
    args.output.write_text(json.dumps(data, separators=(",", ":")) + "\n")
    print(json.dumps(data["summary"], indent=2))
