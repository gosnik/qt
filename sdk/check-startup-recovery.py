"""Verify desktop missing-cwd recovery on a private Xvfb display."""
import argparse
import json
import os
from pathlib import Path
import subprocess
import tempfile
import threading
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

from qt_xvfb import Desktop, child, fingerprint, private_display, window


class Provider(BaseHTTPRequestHandler):
    def do_GET(self):
        self.send_response(200)
        self.send_header("Content-Type", "application/json")
        self.end_headers()
        self.wfile.write(json.dumps({"data": [{"id": "test/model", "context_length": 32000}]}).encode())

    def do_POST(self):
        body = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        self.server.requests.append(body)
        self.send_response(200)
        self.send_header("Content-Type", "text/event-stream")
        self.end_headers()
        self.wfile.write(b'data: {"choices":[{"index":0,"delta":{"role":"assistant","content":"OK"}}]}\n\ndata: {"choices":[{"index":0,"delta":{},"finish_reason":"stop"}]}\n\ndata: [DONE]\n\n')


def check(binary, out, cancel_xy, continue_xy):
    out.mkdir(parents=True, exist_ok=True)
    with (tempfile.TemporaryDirectory() as tmp, private_display(60) as (display, d),
          ThreadingHTTPServer(("127.0.0.1", 0), Provider) as server):
        server.requests = []
        threading.Thread(target=server.serve_forever, daemon=True).start()
        root = Path(tmp)
        home = root / "agent"
        home.mkdir()
        project = root / "project-first"
        project.mkdir()
        session = root / "missing.jsonl"
        session.write_text(json.dumps({"type": "session", "version": 3, "id": "missing-test",
            "timestamp": "2026-01-01T00:00:00Z", "cwd": str(root / "removed")}) + "\n")
        base = f"http://127.0.0.1:{server.server_port}"
        (home / "models.json").write_text(json.dumps({"providers": {
            "openrouter": {"apiKey": "fixture", "baseUrl": base}}}))
        (home / "settings.json").write_text(json.dumps({
            "defaultProvider": "openrouter", "defaultModel": "test/model", "retry": {"enabled": False}}))
        env = dict(HOME=tmp, PATH=os.environ["PATH"], DISPLAY=display,
                   QT_CODING_AGENT_DIR=str(home), XDG_RUNTIME_DIR=tmp, WGPU_BACKEND="vulkan")
        def shot(ui, name):
            time.sleep(.5)
            subprocess.run(["import", "-display", display, "-window", hex(ui.win), str(out / (name + ".png"))], check=True)
        for decision in ("Cancel", "Continue"):
            with child([binary, "--cwd", project, "--session", session, "--model",
                        "openrouter/test/model", "STARTUP-RECOVERY-MARKER"], env=env, cwd=project) as app:
                ui = Desktop(d, window(display, app))
                time.sleep(2)
                assert not server.requests, server.requests
                shot(ui, decision.lower() + "-before")
                # A caller must supply coordinates measured from the captured modal.
                xy = cancel_xy if decision == "Cancel" else continue_xy
                ui.click(*map(int, xy.split(",")))
                if decision == "Cancel":
                    app.wait(timeout=20)
                    time.sleep(.5)
                    assert not server.requests, server.requests
                else:
                    for _ in range(200):
                        if server.requests:
                            break
                        time.sleep(.1)
                    assert len(server.requests) == 1, server.requests
                    users = [m["content"] for m in server.requests[0]["messages"] if m["role"] == "user"]
                    assert json.dumps(users).count("STARTUP-RECOVERY-MARKER") == 1, users
                    systems = [m["content"] for m in server.requests[0]["messages"] if m["role"] == "system"]
                    assert f"<cwd>{project}</cwd>" in json.dumps(systems), systems
                    shot(ui, "continued")
        (out / "requests.json").write_text(json.dumps(server.requests, indent=2))
        server.shutdown()
    print(f"{fingerprint(binary)} startup recovery passed")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--cancel-xy", default="650,491")
    parser.add_argument("--continue-xy", default="590,491")
    args = parser.parse_args()
    check(args.binary.resolve(strict=True), args.output.resolve(), args.cancel_xy, args.continue_xy)
