#!/usr/bin/env python3
"""Check cold/warm model picker discovery on a private X display and loopback."""
import argparse
import ctypes
from contextlib import contextmanager
import csv
import io
import json
import os
from pathlib import Path
import subprocess
import tempfile
import threading
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

from qt_xvfb import Desktop, X, child, fingerprint, window


@contextmanager
def private_display(hz):
    # High private display avoids stale read-only XKB files in shared /tmp.
    display = f":{9000 + os.getpid() % 1000}"
    with child(["Xvfb", display, "-nolisten", "tcp", "-screen", "0",
                "1600x1000x24", "-fakescreenfps", str(hz)]) as server:
        d = None
        for _ in range(100):
            if server.poll() is not None:
                raise RuntimeError("Private Xvfb failed")
            d = X.XOpenDisplay(display.encode())
            if d:
                break
            time.sleep(.1)
        if not d:
            raise RuntimeError("Private Xvfb did not start")
        try:
            yield display, ctypes.c_void_p(d)
        finally:
            X.XCloseDisplay(ctypes.c_void_p(d))



class Catalog(BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def do_GET(self):
        if self.path == "/local/api/tags":
            self.server.local_calls += 1
            body = b'{"models":[]}'
            self.send_response(200)
            self.end_headers()
            self.wfile.write(body)
            return
        if self.path == "/router/credits":
            self.send_response(200)
            self.end_headers()
            self.wfile.write(b'{"data":{"total_credits":0,"total_usage":0}}')
            return
        self.server.calls.append(self.path)
        if self.path != "/router/models":
            self.send_error(404)
            return
        if self.server.hold.is_set():
            self.server.release.wait(20)
        body = json.dumps({"data": [{
            "id": "fixture/unique-catalog-beacon", "name": "Unique Catalog Beacon",
            "architecture": {"output_modalities": ["text"]},
            "supported_parameters": ["tools"],
        }, {
            "id": "fixture/cedar-sibling", "name": "Cedar Sibling",
            "architecture": {"output_modalities": ["text"]},
            "supported_parameters": ["tools"],
        }]}).encode()
        self.send_response(200)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def do_POST(self):
        self.server.posts += 1
        self.send_error(405)


def check(binary, out):
    out.mkdir(parents=True, exist_ok=True)
    with (tempfile.TemporaryDirectory(prefix="qt-picker-") as tmp,
          private_display(60) as (display, d),
          ThreadingHTTPServer(("127.0.0.1", 0), Catalog) as server):
        server.calls, server.posts, server.local_calls = [], 0, 0
        server.hold, server.release = threading.Event(), threading.Event()
        threading.Thread(target=server.serve_forever, daemon=True).start()
        root = Path(tmp)
        home, project = root / "agent", root / "project-first"
        home.mkdir()
        project.mkdir()
        (home / "settings.json").write_text(json.dumps({
            "defaultProvider": "openrouter", "defaultModel": "fixture/unique-catalog-beacon",
            "providers": {"openrouter": {"baseUrl": f"http://127.0.0.1:{server.server_port}/router"}},
            "ollama": {"instances": [{"id": "fixture", "kind": "ollama",
                "baseUrl": f"http://127.0.0.1:{server.server_port}/local", "enabled": True}]},
        }))
        (home / "auth.json").write_text(json.dumps({"openrouter": {"type": "api_key", "key": "fixture"}}))
        env = dict(HOME=tmp, PATH=os.environ["PATH"], QT_CODING_AGENT_DIR=str(home),
                   XDG_RUNTIME_DIR=tmp, XDG_CACHE_HOME=str(root / "cache"), DISPLAY=display,
                   WGPU_BACKEND="vulkan", HTTP_PROXY="http://127.0.0.1:9",
                   HTTPS_PROXY="http://127.0.0.1:9", ALL_PROXY="http://127.0.0.1:9",
                   NO_PROXY="127.0.0.1,localhost")
        counts = {}
        with child([binary, "--cwd", project, "--no-extensions", "--model",
                    "openrouter/fixture/unique-catalog-beacon"], env=env, cwd=project) as app:
            ui = Desktop(d, window(display, app))
            X.XResizeWindow(d, ui.win, 1320, 990)
            X.XFlush(d)
            def shot(name):
                time.sleep(.45)
                path = out / (name + ".png")
                subprocess.run(["import", "-display", display, "-window", hex(ui.win), path], check=True)
                return path

            def words(name):
                path = shot(name)
                tsv = subprocess.check_output(["tesseract", path, "stdout", "tsv"],
                                              stderr=subprocess.DEVNULL, text=True)
                return list(csv.DictReader(io.StringIO(tsv), delimiter="\t"))

            def locate(label, name):
                rows = words(name)
                target = label.lower().split()
                for i in range(len(rows) - len(target) + 1):
                    part = rows[i:i+len(target)]
                    if [r["text"].lower().strip(".,…") for r in part] == target:
                        r = part[0]
                        return int(r["left"]) + int(r["width"]) // 2, int(r["top"]) + int(r["height"]) // 2
                raise AssertionError(f"Missing {label} in {name}.png")

            def wait_calls(n):
                deadline = time.monotonic() + 12
                while len(server.calls) < n and time.monotonic() < deadline:
                    time.sleep(.1)
                assert len(server.calls) >= n, server.calls

            time.sleep(1)
            ui.click(1036, 105)  # Companion chat
            time.sleep(.5)
            ui.click(1036, 105)  # Return to Companion
            time.sleep(.5)
            ui.click(1100, 850)
            ui.key("slash")
            for c in "scoped-models":
                ui.key({"-": "minus"}.get(c, c))
                time.sleep(.04)
            ui.key("Return")
            wait_calls(1)
            time.sleep(1)
            counts["cold_scope"] = [len(server.calls), server.local_calls]
            shot("cold-scope")
            ui.click(*locate("Close", "scope-close"))
            time.sleep(.5)
            # Reopen scoped settings and then normal picker. Neither should fetch again.
            ui.click(1036, 105)  # Return to Companion
            time.sleep(.5)
            ui.click(1100, 850)
            ui.key("slash")
            for c in "scoped-models":
                ui.key({"-": "minus"}.get(c, c))
                time.sleep(.04)
            ui.key("Return")
            time.sleep(1)
            counts["warm_scope"] = [len(server.calls), server.local_calls]
            ui.click(*locate("Close", "warm-scope"))
            time.sleep(.5)
            # Current model button is in the bottom status bar.
            ui.click(520, 970)
            time.sleep(1)
            counts["warm_picker"] = [len(server.calls), server.local_calls]
            shot("warm-picker")
            ui.key("Escape")
            time.sleep(.4)
            ui.click(520, 970)
            time.sleep(.6)
            counts["reopened_picker"] = [len(server.calls), server.local_calls]
            shot("reopened-picker")
            server.hold.set()
            ui.click(*locate("Refresh", "picker-refresh"))
            wait_calls(2)
            rows = words("refresh-pending")
            text = " ".join(r["text"] for r in rows).lower()
            assert "openrouter" in text and "beacon" in text, "Warm provider tree missing during refresh"
            counts["explicit_refresh"] = [len(server.calls), server.local_calls]
            # Search while the catalog response is held. The cached result must
            # remain interactive and visible before the network request completes.
            ui.click(590, 774)
            ui.key("a", "Control_L")
            for c in "cedar":
                ui.key(c)
                time.sleep(.05)
            pending = words("refresh-search")
            pending_text = " ".join(r["text"] for r in pending).lower()
            assert "cedar sibling" in pending_text and "openrouter" in pending_text, pending_text
            assert "unique catalog beacon" not in pending_text, pending_text
            # Select the cached result while the forced refresh is blocked.
            ui.click(*locate("Cedar Sibling", "cached-selection"))
            time.sleep(.4)
            server.release.set()
            time.sleep(1)
            shot("refresh-complete")
            first = counts["cold_scope"]
            assert first[0] == 1 and first[1] >= 1, counts
            assert counts["warm_scope"] == counts["warm_picker"] == counts["reopened_picker"] == first, counts
            assert counts["explicit_refresh"] == [2, first[1] + 1], counts
            assert server.calls == ["/router/models", "/router/models"] and not server.posts, server.calls
            (out / "result.json").write_text(json.dumps({
                "binary_sha256": fingerprint(binary), "counts": counts, "calls": server.calls,
                "pending_provider_tree_visible": True, "posts": server.posts,
            }, indent=2))
        server.shutdown()
    print("PASS", counts)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("output", type=Path)
    args = parser.parse_args()
    check(args.binary.resolve(strict=True), args.output.resolve())
