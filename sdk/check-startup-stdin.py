"""Verify piped stdin, startup file arguments and prompt in the desktop request."""
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import threading
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

from qt_xvfb import child, fingerprint, private_display, window


class Provider(BaseHTTPRequestHandler):
    def do_GET(self):
        data = {"data": [{"id": "test/model", "context_length": 32000,
                          "architecture": {"input_modalities": ["text"]}}]}
        self.send_response(200)
        self.send_header("Content-Type", "application/json")
        self.end_headers()
        self.wfile.write(json.dumps(data).encode())

    def do_POST(self):
        assert self.path == "/chat/completions"
        self.server.requests.append(json.loads(self.rfile.read(int(self.headers["Content-Length"]))))
        self.send_response(200)
        self.send_header("Content-Type", "text/event-stream")
        self.end_headers()
        self.wfile.write(b'data: {"choices":[{"delta":{"content":"ok"},"finish_reason":"stop"}]}\n\ndata: [DONE]\n\n')

    def log_message(self, *args):
        pass


def main(binary):
    with (tempfile.TemporaryDirectory() as tmp, private_display(60) as (display, _),
          ThreadingHTTPServer(("127.0.0.1", 0), Provider) as server):
        server.requests = []
        threading.Thread(target=server.serve_forever, daemon=True).start()
        root = Path(tmp)
        home = root / "agent"
        project = root / "project-first"
        home.mkdir()
        project.mkdir()
        (project / "notes.md").write_text("FILE-BEACON-STARTUP")
        base = f"http://127.0.0.1:{server.server_port}"
        (home / "models.json").write_text(json.dumps({"providers": {
            "openrouter": {"apiKey": "fixture", "baseUrl": base}}}))
        (home / "settings.json").write_text(json.dumps({
            "defaultProvider": "openrouter", "defaultModel": "test/model"}))
        env = dict(HOME=tmp, PATH=os.environ["PATH"], QT_CODING_AGENT_DIR=str(home),
                   XDG_RUNTIME_DIR=tmp, DISPLAY=display, WGPU_BACKEND="vulkan")
        args = [str(binary), "--cwd", str(project), "--no-extensions", "--model",
                "openrouter/test/model", "@notes.md", "PROMPT-BEACON-STARTUP"]
        with child(args, env=env, cwd=project, stdin=subprocess.PIPE) as app:
            app.stdin.write(b"STDIN-BEACON-STARTUP\n")
            app.stdin.close()
            window(display, app)
            for _ in range(150):
                if server.requests:
                    break
                time.sleep(.1)
            time.sleep(1)
            assert len(server.requests) == 1, server.requests
            messages = server.requests[0]["messages"]
            users = [m["content"] for m in messages if m["role"] == "user"]
            body = json.dumps(users)
            for marker in ["STDIN-BEACON-STARTUP", "FILE-BEACON-STARTUP", "PROMPT-BEACON-STARTUP"]:
                assert body.count(marker) == 1, (marker, users)
            assert len(users) == 1 and isinstance(users[0], str), users
            assert users[0].index("STDIN-BEACON-STARTUP") < users[0].index("FILE-BEACON-STARTUP") < users[0].index("PROMPT-BEACON-STARTUP"), users
            print(f"{fingerprint(binary)}: one POST; stdin, file and prompt markers each occur once")
        server.shutdown()


if __name__ == "__main__":
    main(Path(sys.argv[1]).resolve())
