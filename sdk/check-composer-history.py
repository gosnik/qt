#!/usr/bin/env python3
"""Verify composer history across a process restart on a private Xvfb display."""
import argparse
import json
import os
from pathlib import Path
import subprocess
import tempfile
import threading
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

from qt_xvfb import Desktop, X, XT, child, fingerprint, private_display, window


class Provider(BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def do_GET(self):
        body = json.dumps({"data": [{"id": "test/model", "context_length": 32000}]}).encode()
        self.send_response(200)
        self.send_header("Content-Type", "application/json")
        self.end_headers()
        self.wfile.write(body)

    def do_POST(self):
        request = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        self.server.requests.append(request)
        self.send_response(200)
        self.send_header("Content-Type", "text/event-stream")
        self.end_headers()
        self.wfile.write(b'data: {"choices":[{"index":0,"delta":{"role":"assistant","content":"Recorded"},"finish_reason":null}]}\n\ndata: {"choices":[{"index":0,"delta":{},"finish_reason":"stop"}]}\n\ndata: [DONE]\n\n')


def wait(check, label, timeout=12):
    start = time.monotonic()
    while not check():
        if time.monotonic() - start > timeout:
            raise RuntimeError(f"Timed out: {label}")
        time.sleep(.1)


def chord(ui, key):
    code = X.XKeysymToKeycode(ui.d, X.XStringToKeysym(b"Control_L"))
    XT.XTestFakeKeyEvent(ui.d, code, 1, 0)
    X.XFlush(ui.d)
    time.sleep(.12)
    ui.key(key)
    time.sleep(.23)
    XT.XTestFakeKeyEvent(ui.d, code, 0, 0)
    X.XFlush(ui.d)
    time.sleep(.15)


def clipboard(env):
    script = ("import tkinter as t; r=t.Tk(); r.withdraw(); "
              "print(r.clipboard_get(), end='')")
    return subprocess.check_output(["/usr/bin/python3", "-c", script], env=env, timeout=5).decode()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("output", type=Path)
    args = parser.parse_args()
    binary = args.binary.resolve(strict=True)
    args.output.mkdir(parents=True, exist_ok=True)
    with (tempfile.TemporaryDirectory() as folder, private_display(60) as (display, d),
          ThreadingHTTPServer(("127.0.0.1", 0), Provider) as server):
        server.requests = []
        threading.Thread(target=server.serve_forever, daemon=True).start()
        root = Path(folder)
        home = root / "agent"
        project = root / "project-first"
        home.mkdir()
        project.mkdir()
        (home / "models.json").write_text(json.dumps({"providers": {"openrouter": {
            "apiKey": "fixture", "baseUrl": f"http://127.0.0.1:{server.server_port}"
        }}}))
        (home / "settings.json").write_text(json.dumps({
            "defaultProvider": "openrouter", "defaultModel": "test/model", "retry": {"enabled": False}
        }))
        env = dict(HOME=folder, PATH=os.environ["PATH"], DISPLAY=display,
                   QT_CODING_AGENT_DIR=str(home), XDG_RUNTIME_DIR=folder, WGPU_BACKEND="vulkan")
        def launch():
            return child([binary, "--cwd", project, "--no-extensions", "--model", "openrouter/test/model"], env=env, cwd=project)
        def chat(app):
            ui = Desktop(d, window(display, app))
            time.sleep(1)
            ui.click(1036, 105)
            time.sleep(.5)
            ui.click(1039, 749)
            time.sleep(.3)
            return ui
        def type_text(ui, text):
            for key in text:
                ui.key("space" if key == " " else key)
                time.sleep(.045)
            time.sleep(.2)
        def read_draft(ui):
            chord(ui, "a")
            chord(ui, "c")
            time.sleep(.25)
            value = clipboard(env)
            ui.key("End")
            time.sleep(.15)
            return value
        def shot(ui, name):
            subprocess.run(["import", "-display", display, "-window", hex(ui.win),
                            str(args.output / (name + ".png"))], check=True)
        try:
            with launch() as app:
                ui = chat(app)
                for n, prompt in enumerate(("first prompt", "second prompt"), 1):
                    type_text(ui, prompt)
                    ui.key("Return")
                    wait(lambda: len(server.requests) >= n, f"loopback request {n}")
                    time.sleep(1)
                history = home / "history.jsonl"
                wait(lambda: history.exists() and b"second prompt" in history.read_bytes(), "history persisted")
                before = history.read_bytes()
                assert b"first prompt" in before
            with launch() as app:
                ui = chat(app)
                # A nonempty draft is edited normally. History starts from an
                # empty composer; Up on a nonempty draft must not replace it.
                type_text(ui, "unsent draft")
                ui.key("Up")
                time.sleep(.2)
                value = read_draft(ui)
                assert value == "unsent draft", ("Up replaced a nonempty draft", value)
                chord(ui, "a")
                ui.key("BackSpace")
                time.sleep(.2)
                observed = []
                for key, expected in [("Up", "second prompt"), ("Up", "first prompt"),
                                      ("Down", "second prompt"), ("Down", "")]:
                    ui.key(key)
                    time.sleep(.25)
                    if expected:
                        value = read_draft(ui)
                    else:
                        # Copying an empty selection leaves the old clipboard
                        # intact. Type a probe to establish the buffer is empty.
                        shot(ui, "restored-empty")
                        ui.key("x")
                        time.sleep(.25)
                        assert read_draft(ui) == "x", "Down did not restore the empty draft"
                        chord(ui, "a")
                        ui.key("BackSpace")
                        time.sleep(.2)
                        value = ""
                    observed.append([key, value])
                    assert value == expected, (key, value, expected)
                shot(ui, "after-history")
                time.sleep(.5)
                assert len(server.requests) == 2, "history navigation submitted a request"
                assert history.read_bytes() == before, "navigation changed persisted history"
            (args.output / "result.json").write_text(json.dumps({
                "binary_sha256": fingerprint(binary), "observed": observed,
                "loopback_posts": len(server.requests), "history_unchanged": True,
                "nonempty_draft_preserved": True
            }, indent=2) + "\n")
            print("PASS: restart, Up/Down, draft protection and two loopback POSTs only")
        finally:
            server.shutdown()


if __name__ == "__main__":
    main()
