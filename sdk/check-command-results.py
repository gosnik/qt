#!/usr/bin/env python3
"""Verify overlapping local slash results and thread ownership on private Xvfb."""
import argparse
import csv
import io
import json
import os
from pathlib import Path
import subprocess as sp
import tempfile
import threading
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

from qt_novelist import copy
from qt_xvfb import Desktop, X, child, fingerprint, private_display, window


class Loopback(BaseHTTPRequestHandler):
    def do_GET(self):
        self.send_response(200)
        self.end_headers()
        self.wfile.write(b'{"data":[]}')

    def do_POST(self):
        self.server.posts += 1
        self.send_error(500)


def check(binary, output):
    output.mkdir(parents=True, exist_ok=True)
    with (tempfile.TemporaryDirectory(prefix="qt-command-results-") as tmp,
          private_display(60) as (display, d),
          ThreadingHTTPServer(("127.0.0.1", 0), Loopback) as server):
        server.posts = 0
        threading.Thread(target=server.serve_forever, daemon=True).start()
        root = Path(tmp)
        home, project = root / "home", root / "project-first"
        home.mkdir()
        project.mkdir()
        (home / "models.json").write_text(json.dumps({"providers": {"openrouter": {
            "apiKey": "fixture", "baseUrl": f"http://127.0.0.1:{server.server_port}"}}}))
        (home / "settings.json").write_text(json.dumps({
            "defaultProvider": "openrouter", "defaultModel": "test/model",
            "retry": {"enabled": False}, "memory": {"enabled": False},
        }))
        slow, quick = root / "slow.rhai", root / "quick.rhai"
        slow.write_text('''
fn activate() { registerCommand("slow", "Delayed fixture", "Wait for release"); }
fn command_slow(args) {
    pi::exec(#{command: "sh", args: ["-c", "printf started > started; while [ ! -e release ]; do sleep .05; done"], timeout: 60000});
    #{text: "SLOW-DONE"}
}
''')
        quick.write_text('''
fn activate() { registerCommand("quick", "Quick fixture", "Return immediately"); }
fn command_quick(args) { #{text: "QUICK-DONE"} }
''')
        env = dict(HOME=tmp, PATH=os.environ["PATH"], DISPLAY=display,
                   QT_CODING_AGENT_DIR=str(home), XDG_RUNTIME_DIR=tmp, WGPU_BACKEND="vulkan")
        with child([binary, "--cwd", project, "--extension", slow, "--extension", quick,
                    "--model", "openrouter/test/model"], env=env, cwd=project) as app:
            ui = Desktop(d, window(display, app))
            X.XResizeWindow(d, ui.win, 1320, 990)
            X.XFlush(d)
            time.sleep(2)

            def click(x, y):
                ui.click(x, y)
                time.sleep(.6)

            def shot(name):
                time.sleep(.7)
                path = output / (name + ".png")
                sp.run(["import", "-display", display, "-window", hex(ui.win), path], check=True)
                return path

            def text(path):
                return sp.check_output(["tesseract", path, "stdout", "--psm", "11"],
                                       text=True, stderr=sp.DEVNULL).lower()

            def normalized(path):
                return "".join(c for c in text(path) if c.isalnum())

            def type_text(value):
                for c in value:
                    ui.key({"/": "slash", "-": "minus", " ": "space"}.get(c, c))
                    time.sleep(.035)

            def submit(value):
                click(1100, 850)
                ui.key("a", "Control_L")
                type_text(value)
                time.sleep(.5)
                ui.key("Return")
                time.sleep(.8)

            def find(label, path):
                crop = sp.check_output(["convert", path, "-crop", "390x890+930+60",
                                        "-resize", "200%", "png:-"])
                tsv = sp.check_output(["tesseract", "stdin", "stdout", "--psm", "11", "tsv"],
                                      input=crop, stderr=sp.DEVNULL).decode()
                rows = [r for r in csv.DictReader(io.StringIO(tsv), delimiter="\t")
                        if r["text"].strip()]
                norm = lambda s: "".join(c for c in s.lower() if c.isalnum())
                for i in range(len(rows)):
                    for n in range(1, 5):
                        part = rows[i:i+n]
                        if max(int(r["top"]) for r in part) - min(int(r["top"]) for r in part) > 36:
                            continue
                        if norm(" ".join(r["text"] for r in part)) == norm(label):
                            x = min(int(r["left"]) for r in part)
                            y = min(int(r["top"]) for r in part)
                            return (930 + (x + max(int(r["left"])+int(r["width"]) for r in part))//4,
                                    60 + (y + max(int(r["top"])+int(r["height"]) for r in part))//4)
                return None

            def draft():
                click(1100, 850)
                ui.key("a", "Control_L")
                value = copy(ui, display)
                ui.key("End")
                return value

            try:
                click(1036, 105)
                submit("/slow private-slow-token")
                deadline = time.monotonic() + 15
                while not (project / "started").exists() and time.monotonic() < deadline:
                    time.sleep(.1)
                assert (project / "started").exists(), "Slow command did not start"
                submit("/quick private-quick-token")
                quick = shot("quick-before-release")
                assert "quickdone" in normalized(quick), text(quick)
                assert not (project / "release").exists()
                click(170, 66)
                click(57, 105)
                click(1036, 105)
                click(1100, 850)
                type_text("draft in b")
                before = shot("b-before-release")
                assert "slowdone" not in normalized(before) and "quickdone" not in normalized(before)
                (project / "release").touch()
                time.sleep(2)
                after = shot("b-after-release")
                assert "slowdone" not in normalized(after) and "quickdone" not in normalized(after)
                assert draft() == "draft in b"
                click(170, 66)
                click(65, 225)
                click(1036, 105)
                both = shot("a-results")
                compact = normalized(both)
                assert "slowdone" in compact and "quickdone" in compact, text(both)
                assert "privateslowtoken" not in compact and "privatequicktoken" not in compact, text(both)
                clear = find("Clear results", both)
                assert clear, text(both)
                click(*clear)
                cleared = shot("a-cleared")
                compact = normalized(cleared)
                assert "slowdone" not in compact and "quickdone" not in compact, text(cleared)
                click(170, 66)
                # Return to B through its row and verify the unsent draft remains.
                click(65, 195)
                click(1036, 105)
                assert draft() == "draft in b"
                assert server.posts == 0, f"Unexpected provider POSTs: {server.posts}"
                (output / "observations.json").write_text(json.dumps({
                    "binary_sha256": fingerprint(binary), "provider_posts": server.posts,
                    "quick_before_slow_release": True, "both_on_a": True,
                    "b_draft_preserved": True, "clear_results": True,
                    "arguments_absent_from_results": True,
                }, indent=2) + "\n")
            finally:
                (project / "release").touch()
        server.shutdown()
    print("PASS overlapping local commands, thread ownership, clear and draft preservation")


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("binary", type=Path)
    p.add_argument("output", type=Path)
    a = p.parse_args()
    check(a.binary.resolve(strict=True), a.output.resolve())
