"""Verify live shell output and provider retry on a private Xvfb display."""
import argparse
import json
import os
from pathlib import Path
import subprocess
import tempfile
import threading
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

from qt_xvfb import Desktop, X, child, fingerprint, private_display, window


class Provider(BaseHTTPRequestHandler):
    def do_GET(self):
        self.send_response(200)
        self.send_header("Content-Type", "application/json")
        self.end_headers()
        data = {"total_credits": 50, "total_usage": 1} if self.path == "/credits" else [
            {"id": "test/model", "context_length": 32000}]
        self.wfile.write(json.dumps({"data": data}).encode())

    def do_POST(self):
        self.rfile.read(int(self.headers["Content-Length"]))
        self.server.posts += 1
        if self.server.posts == 1:
            self.send_response(503)
            self.send_header("Content-Type", "application/json")
            self.end_headers()
            self.wfile.write(b'{"error":{"message":"Service unavailable fixture"}}')
            return
        self.send_response(200)
        self.send_header("Content-Type", "text/event-stream")
        self.end_headers()
        self.wfile.write(b'data: {"choices":[{"index":0,"delta":{"role":"assistant","content":"Recovered fixture"},"finish_reason":"stop"}]}\n\ndata: [DONE]\n\n')


def check(binary, output):
    output.mkdir(parents=True, exist_ok=True)
    with (tempfile.TemporaryDirectory() as tmp, private_display(60) as (display, d),
          ThreadingHTTPServer(("127.0.0.1", 0), Provider) as server):
        server.posts = 0
        threading.Thread(target=server.serve_forever, daemon=True).start()
        root = Path(tmp)
        home, project = root / "qt", root / "project-first"
        home.mkdir()
        project.mkdir()
        (home / "models.json").write_text(json.dumps({"providers": {"openrouter": {
            "apiKey": "fixture", "baseUrl": f"http://127.0.0.1:{server.server_port}"}}}))
        (home / "settings.json").write_text(json.dumps({
            "defaultProvider": "openrouter", "defaultModel": "test/model",
            "retry": {"enabled": True, "maxRetries": 1, "baseDelayMs": 6000,
                      "provider": {"maxRetries": 0}}}))
        env = dict(HOME=tmp, PATH=os.environ["PATH"], DISPLAY=display, QT_CODING_AGENT_DIR=str(home),
                   XDG_RUNTIME_DIR=tmp, WGPU_BACKEND="vulkan")
        with child([binary, "--cwd", project, "--no-extensions", "--model", "openrouter/test/model"],
                   env=env, cwd=project) as app:
            ui = Desktop(d, window(display, app))
            X.XResizeWindow(d, ui.win, 1320, 990)
            X.XFlush(d)
            time.sleep(1)
            ui.click(1036, 105)
            time.sleep(.6)

            def shot(name):
                path = output / (name + ".png")
                subprocess.run(["import", "-display", display, "-window", hex(ui.win), path], check=True)
                return subprocess.check_output(["tesseract", path, "stdout"], stderr=subprocess.DEVNULL,
                                               text=True).lower()

            def type_text(text):
                for ch in text:
                    if ch == "!":
                        ui.key("1", "Shift_L")
                    elif ch == ";":
                        ui.key("semicolon")
                    else:
                        ui.key({" ": "space"}.get(ch, ch))
                    time.sleep(.015)

            ui.click(1100, 850)
            type_text("!echo first; sleep 5; echo second")
            ui.key("Return")
            time.sleep(1.2)
            running = shot("shell-running")
            assert "running shell" in running and "first" in running, "Live output not visible"
            time.sleep(5)
            assert "shell" in shot("shell-finished"), "Finished result missing"
            ui.click(1100, 850)
            type_text("Retry probe")
            ui.key("Return")
            for _ in range(50):
                if server.posts:
                    break
                time.sleep(.1)
            time.sleep(.7)
            assert "retrying" in shot("retry"), "Retry status not visible"
            time.sleep(7)
            assert server.posts == 2, server.posts
            assert "recovered fixture" in shot("recovered"), "Recovery reply not visible"
        server.shutdown()
    print(f"Verified {fingerprint(binary)}; evidence in {output}")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("output", type=Path)
    args = parser.parse_args()
    check(args.binary.resolve(strict=True), args.output.resolve())
