"""Exercise Escape outside the composer during a loopback stream on private X11."""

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
    def do_GET(self):
        self.send_response(200)
        self.end_headers()
        data = (
            [{"id": "test/model", "context_length": 32000}]
            if self.path == "/models"
            else {"total_credits": 50, "total_usage": 1}
        )
        self.wfile.write(json.dumps({"data": data}).encode())

    def do_POST(self):
        self.rfile.read(int(self.headers["Content-Length"]))
        self.server.posts += 1
        self.send_response(200)
        self.send_header("Content-Type", "text/event-stream")
        self.end_headers()
        self.wfile.write(
            b'data: {"choices":[{"index":0,"delta":{"role":"assistant","content":"Streaming sentinel"},"finish_reason":null}]}\n\n'
        )
        self.wfile.flush()
        self.server.started.set()
        self.server.resume.wait(45)
        try:
            self.wfile.write(
                b'data: {"choices":[{"index":0,"delta":{"content":"Late completion"},"finish_reason":"stop"}]}\n\ndata: [DONE]\n\n'
            )
            self.wfile.flush()
        except (BrokenPipeError, ConnectionResetError):
            pass


def check(binary, output):
    output.mkdir(parents=True, exist_ok=True)
    with (
        tempfile.TemporaryDirectory() as tmp,
        private_display(60) as (display, d),
        ThreadingHTTPServer(("127.0.0.1", 0), Provider) as server,
    ):
        server.started, server.resume, server.posts = (
            threading.Event(),
            threading.Event(),
            0,
        )
        threading.Thread(target=server.serve_forever, daemon=True).start()
        root = Path(tmp)
        home, project = root / "qt", root / "project-first"
        home.mkdir()
        project.mkdir()
        (project / "Draft.md").write_text("# Draft\nOriginal\n")
        (home / "models.json").write_text(
            json.dumps(
                {
                    "providers": {
                        "openrouter": {
                            "apiKey": "fixture",
                            "baseUrl": f"http://127.0.0.1:{server.server_port}",
                        }
                    }
                }
            )
        )
        (home / "settings.json").write_text(
            json.dumps({"defaultProvider": "openrouter", "defaultModel": "test/model"})
        )
        env = dict(
            HOME=tmp,
            PATH=os.environ["PATH"],
            DISPLAY=display,
            QT_CODING_AGENT_DIR=str(home),
            XDG_RUNTIME_DIR=tmp,
            WGPU_BACKEND="vulkan",
        )
        with child(
            [
                binary,
                "--cwd",
                project,
                "--no-extensions",
                "--model",
                "openrouter/test/model",
            ],
            env=env,
            cwd=project,
        ) as app:
            ui = Desktop(d, window(display, app))
            X.XResizeWindow(d, ui.win, 1320, 990)
            X.XFlush(d)
            time.sleep(1)
            ui.click(1036, 105)
            time.sleep(0.6)
            ui.click(1100, 850)
            for ch in "Escape probe":
                ui.key({" ": "space"}.get(ch, ch))
            ui.key("Return")
            assert server.started.wait(12), "No provider request"
            time.sleep(0.8)

            def shot(name):
                path = output / (name + ".png")
                subprocess.run(
                    ["import", "-display", display, "-window", hex(ui.win), path],
                    check=True,
                )
                return subprocess.check_output(
                    ["tesseract", path, "stdout"], stderr=subprocess.DEVNULL, text=True
                ).lower()

            assert "streaming sentinel" in shot("streaming")
            # An editor overlay gets the first Escape before the global run binding.
            ui.click(53, 215)
            time.sleep(0.8)
            ui.click(399, 265)
            ctrl = X.XKeysymToKeycode(d, X.XStringToKeysym(b"Control_L"))
            XT.XTestFakeKeyEvent(d, ctrl, 1, 0)
            X.XFlush(d)
            time.sleep(0.12)
            ui.key("f")
            time.sleep(0.12)
            XT.XTestFakeKeyEvent(d, ctrl, 0, 0)
            X.XFlush(d)
            time.sleep(0.6)
            assert "hide find" in shot("find"), "Find did not open"
            ui.key("Escape")
            time.sleep(0.7)
            closed = shot("find-closed")
            assert "hide find" not in closed and "cancelled" not in closed, closed
            assert (project / "Draft.md").read_text() == "# Draft\nOriginal\n"
            # Opening prose follows the selection into Context. Return to Chat
            # to confirm the first Escape left this reply running.
            ui.click(1036, 105)
            time.sleep(0.6)
            active = shot("still-streaming")
            assert "streaming sentinel" in active and "cancelled" not in active, active
            # Focus a non-composer surface before Escape.
            ui.click(250, 110)
            ui.key("Escape")
            time.sleep(1)
            cancelled = shot("after-escape")
            assert "cancel" in cancelled, "Cancellation status not visible"
            server.resume.set()
            time.sleep(1)
            completed = shot("after-release")
            assert "late completion" not in completed, (
                "Escape did not cancel stream outside composer"
            )
            assert server.posts == 1
            print(
                "Escape outside composer suppressed late completion; cancelled screenshot:",
                "cancel" in cancelled,
            )
        server.shutdown()
    print(f"Verified {fingerprint(binary)}; evidence in {output}")


if __name__ == "__main__":
    p = argparse.ArgumentParser()
    p.add_argument("binary", type=Path)
    p.add_argument("output", type=Path)
    a = p.parse_args()
    check(a.binary.resolve(strict=True), a.output.resolve())
