"""Check RPC image payload and cancelled, expired and duplicate UI replies locally."""
import base64
import json
import os
from pathlib import Path
import queue
import subprocess
import sys
import tempfile
import threading
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

PNG = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII="


class Provider(BaseHTTPRequestHandler):
    def reply(self, body, mime):
        self.send_response(200)
        self.send_header("Content-Type", mime)
        self.end_headers()
        self.wfile.write(body)

    def do_GET(self):
        data = {"models": [{"name": "m"}]}
        self.reply(json.dumps(data).encode(), "application/json")

    def do_POST(self):
        data = self.rfile.read(int(self.headers["Content-Length"]))
        if self.path.endswith("/api/show"):
            self.reply(b'{"capabilities":["completion","vision","tools"],"model_info":{"x.context_length":32768}}', "application/json")
        elif self.path.endswith("/chat/completions"):
            self.server.requests.append(json.loads(data))
            self.reply(b'data: {"choices":[{"delta":{"content":"ok"},"finish_reason":"stop"}]}\n\ndata: [DONE]\n\n', "text/event-stream")
        else:
            raise AssertionError(self.path)

    def log_message(self, *args):
        pass


def main(binary):
    with tempfile.TemporaryDirectory() as tmp, ThreadingHTTPServer(("127.0.0.1", 0), Provider) as server:
        server.requests = []
        threading.Thread(target=server.serve_forever, daemon=True).start()
        root = Path(tmp)
        home, work = root / "agent", root / "work"
        home.mkdir()
        work.mkdir()
        (home / "settings.json").write_text(json.dumps({
            "ollama": {"instances": [{"id": "mock", "baseUrl": f"http://127.0.0.1:{server.server_port}"}]},
            "defaultProvider": "ollama:mock", "defaultModel": "m",
            "retry": {"enabled": False}, "compaction": {"enabled": False},
            "memory": {"enabled": False}}))
        (work / "ask.rhai").write_text('''
fn activate() { registerCommand("hurry", "Hurry", "Timed input"); registerCommand("ask", "Ask", "Confirm"); }
fn command_hurry(args) {
    let value = ctx::ui::input(#{ title: "Quick", timeout: 200 });
    ctx::ui::notify(#{ message: `input=${value}` });
    #{ text: "done" }
}
fn command_ask(args) {
    let value = ctx::ui::confirm(#{ title: "Confirm", message: "Proceed?" });
    ctx::ui::notify(#{ message: `confirmed=${value}` });
    #{ text: "done" }
}
''')
        env = dict(HOME=tmp, PATH=os.environ["PATH"], QT_CODING_AGENT_DIR=str(home))
        app = subprocess.Popen([str(binary), "--mode", "rpc", "--no-session", "-e", "ask.rhai"],
                               cwd=work, env=env, stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                               stderr=subprocess.PIPE, text=True, bufsize=1)
        events = queue.Queue()
        def read():
            for line in app.stdout:
                events.put(json.loads(line))
        threading.Thread(target=read, daemon=True).start()
        def send(obj):
            app.stdin.write(json.dumps(obj) + "\n")
            app.stdin.flush()
        seen = []
        def wait(predicate):
            end = time.monotonic() + 15
            while time.monotonic() < end:
                value = events.get(timeout=max(.01, end - time.monotonic()))
                seen.append(value)
                if predicate(value):
                    return value
            raise TimeoutError(seen)
        def response(id):
            return wait(lambda x: x.get("type") == "response" and x.get("id") == id)
        def ui(method):
            return wait(lambda x: x.get("type") == "extension_ui_request" and x.get("method") == method)
        try:
            send({"id": "image", "type": "prompt", "message": "Inspect image",
                  "images": [{"type": "image", "data": PNG, "mimeType": "image/png"}]})
            assert response("image")["success"]
            wait(lambda x: x.get("type") == "agent_end")
            assert len(server.requests) == 1
            content = [m for m in server.requests[0]["messages"] if m["role"] == "user"][-1]["content"]
            assert [c["image_url"]["url"] for c in content if c["type"] == "image_url"] == ["data:image/png;base64," + PNG], content
            send({"id": "ask", "type": "prompt", "message": "/ask"})
            request = ui("confirm")
            send({"type": "extension_ui_response", "id": request["id"], "cancelled": True})
            assert ui("notify")["message"] == "confirmed=false"
            assert response("ask")["success"]
            send({"type": "extension_ui_response", "id": request["id"], "confirmed": True})
            duplicate = wait(lambda x: x.get("command") == "invalid")
            assert "duplicate extension ui response id" in duplicate["error"], duplicate
            send({"id": "hurry", "type": "prompt", "message": "/hurry"})
            expired = ui("input")
            assert ui("notify")["message"] == "input="
            assert response("hurry")["success"]
            send({"type": "extension_ui_response", "id": expired["id"], "value": "too late"})
            send({"id": "state", "type": "get_state"})
            assert response("state")["success"]
            assert len(server.requests) == 1
            print("RPC image data URI once; cancelled confirm, duplicate rejection, expired response and subsequent state verified")
        finally:
            app.stdin.close()
            try:
                app.wait(timeout=5)
            except subprocess.TimeoutExpired:
                app.kill()
                app.wait()
            server.shutdown()


if __name__ == "__main__":
    main(Path(sys.argv[1]).resolve())
