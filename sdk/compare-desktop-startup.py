#!/usr/bin/env python3
"""Compare launch to first nonblank desktop pixels in fresh private X11 sessions."""
import argparse
import json
import os
from pathlib import Path
import statistics
import tempfile
import time

from qt_xvfb import Desktop, child, fingerprint, private_display, window


def launch(binary):
    with tempfile.TemporaryDirectory() as folder, private_display(60) as (display, connection):
        project = Path(folder) / "project-first"
        project.mkdir()
        (project / "article.md").write_text("Startup check.\n")
        env = dict(HOME=folder, PATH=os.environ["PATH"], DISPLAY=display,
                   QT_CODING_AGENT_DIR=str(project.parent / "agent"), XDG_RUNTIME_DIR=folder)
        started = time.monotonic()
        with child([binary, "--cwd", project, "--offline", "--no-extensions"],
                   env=env, cwd=project) as app:
            ui = Desktop(connection, window(display, app))
            while time.monotonic() - started < 15:
                pixels = ui.pixels(0, 0, 1320, 880)
                elapsed = time.monotonic() - started
                if len(set(pixels[::13])) > 40:
                    return round(elapsed * 1000, 2)
                time.sleep(.01)
            raise RuntimeError(f"{binary}: no nonblank pixels within 15s")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("before", type=Path)
    parser.add_argument("after", type=Path)
    args = parser.parse_args()
    binaries = [path.resolve(strict=True) for path in (args.before, args.after)]
    results = [dict(binary_sha256=fingerprint(binary), samples_ms=[]) for binary in binaries]
    order = [0, 1, 1, 0] * 2
    for index in order:
        results[index]["samples_ms"].append(launch(binaries[index]))
    for result in results:
        result["median_ms"] = round(statistics.median(result["samples_ms"]), 2)
    print(json.dumps(dict(order=order, before=results[0], after=results[1]), indent=2))


if __name__ == "__main__":
    main()
