#!/usr/bin/env python3
"""Check /model refresh per-provider results on a private display and loopback."""
import argparse
import json
import os
from pathlib import Path
import re
import subprocess
import tempfile
import threading
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

from qt_xvfb import Desktop, X, child, fingerprint, private_display, window


class Catalog(BaseHTTPRequestHandler):
    def do_GET(self):
        self.server.calls.append(self.path)
        if self.path == "/router/models":
            status = 200
            body = {"data": [{"id": "fixture/refresh-model", "name": "Refresh fixture",
                               "architecture": {"output_modalities": ["text"]},
                               "supported_parameters": ["tools"]}]}
        elif self.path == "/openai/models":
            status, body = 401, {"error": {"message": "Fixture catalog denied"}}
        else:
            status, body = 404, {}
        self.send_response(status)
        self.send_header("Content-Type", "application/json")
        self.end_headers()
        self.wfile.write(json.dumps(body).encode())

    def do_POST(self):
        self.server.posts += 1
        self.send_error(405)

    def log_message(self, *args):
        pass


def check(binary, out):
    out.mkdir(parents=True, exist_ok=True)
    with (tempfile.TemporaryDirectory(prefix="qt-refresh-") as tmp,
          private_display(60) as (display, d),
          ThreadingHTTPServer(("127.0.0.1", 0), Catalog) as server):
        server.calls, server.posts = [], 0
        threading.Thread(target=server.serve_forever, daemon=True).start()
        root = Path(tmp)
        home, project = root / "agent", root / "project-first"
        home.mkdir()
        project.mkdir()
        base = f"http://127.0.0.1:{server.server_port}"
        (home / "settings.json").write_text(json.dumps({
            "defaultProvider": "openrouter", "defaultModel": "fixture/refresh-model",
            "providers": {"openrouter": {"baseUrl": base + "/router"},
                          "openai": {"baseUrl": base + "/openai"}},
        }))
        (home / "auth.json").write_text(json.dumps({
            p: {"type": "api_key", "key": "fixture"} for p in ("openrouter", "openai")
        }))
        # Do not inherit credentials, proxy bypasses, display settings or user homes.
        # Any unexpected non-loopback HTTP connection is sent to a closed local port.
        env = dict(HOME=tmp, PATH=os.environ["PATH"], QT_CODING_AGENT_DIR=str(home),
                   XDG_RUNTIME_DIR=tmp, XDG_CACHE_HOME=str(root / "cache"), DISPLAY=display,
                   WGPU_BACKEND="vulkan", HTTP_PROXY="http://127.0.0.1:9",
                   HTTPS_PROXY="http://127.0.0.1:9", ALL_PROXY="http://127.0.0.1:9",
                   NO_PROXY="127.0.0.1,localhost")
        with child([binary, "--cwd", project, "--no-extensions", "--model",
                    "openrouter/fixture/refresh-model"], env=env, cwd=project) as app:
            ui = Desktop(d, window(display, app))
            X.XResizeWindow(d, ui.win, 1320, 990)
            X.XFlush(d)
            time.sleep(1)
            ui.click(1036, 105)
            time.sleep(.5)
            ui.click(1100, 850)
            for c in "/model refresh":
                ui.key({"/": "slash", " ": "space"}.get(c, c))
                time.sleep(.04)
            time.sleep(.6)
            def capture(name):
                path = out / (name + ".png")
                subprocess.run(["import", "-display", display, "-window", hex(ui.win), path], check=True)
                return path
            capture("draft")
            before = len(server.calls)
            ui.key("Return")
            deadline = time.monotonic() + 25
            while not {"/router/models", "/openai/models"}.issubset(server.calls[before:]):
                if time.monotonic() >= deadline:
                    capture("timeout")
                    raise AssertionError(f"refresh calls missing: {server.calls[before:]} (all: {server.calls})")
                time.sleep(.1)
            time.sleep(2)
            capture("refresh-collapsed")
            ui.click(951, 207)  # Expand the command result to show provider details.
            time.sleep(.6)
            path = capture("refresh")
            text = subprocess.check_output(["tesseract", path, "stdout", "--psm", "11"],
                                           text=True, stderr=subprocess.DEVNULL).lower()
            assert "model refresh" in text, text
            lines = text.splitlines()
            assert any("openrouter" in line and "models" in line for line in lines), text
            assert any("openai" in line and "unavailable" in line for line in lines), text
            assert "fixture/refresh-model" in text, "Current model changed or is not visible"
            assert server.posts == 0
            (out / "result.json").write_text(json.dumps({
                "binary_sha256": fingerprint(binary), "refresh_calls": server.calls[before:],
                "provider_posts": server.posts, "visible": text,
            }, indent=2))
    print("PASS: loopback success and failure catalog results visible")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("output", type=Path)
    args = parser.parse_args()
    check(args.binary.resolve(strict=True), args.output.resolve())
