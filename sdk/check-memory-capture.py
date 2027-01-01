"""Run an isolated, CPU-only QT capture child against a supplied local GGUF."""
import argparse
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
import os
from pathlib import Path
import sqlite3
import subprocess
import tempfile
import threading


class Parent(BaseHTTPRequestHandler):
    def do_POST(self):
        assert self.path == "/v1/chat/completions"
        self.server.requests.append(json.loads(self.rfile.read(int(self.headers["Content-Length"]))))
        self.send_response(200)
        self.send_header("Content-Type", "text/event-stream")
        self.end_headers()
        self.wfile.write(b'data: {"choices":[{"index":0,"delta":{"role":"assistant","content":"We will use amber for overdue inspections."},"finish_reason":"stop"}]}\n\ndata: [DONE]\n\n')


def check(cli, model):
    with tempfile.TemporaryDirectory() as tmp, ThreadingHTTPServer(("127.0.0.1", 0), Parent) as server:
        server.requests = []
        threading.Thread(target=server.serve_forever, daemon=True).start()
        home, project = Path(tmp) / "agent", Path(tmp) / "project"
        home.mkdir()
        project.mkdir()
        settings = {
            "memory": {"enabled": True, "capture": {"model": "llama/capture", "failOpen": False}},
            "llama": {"backend": {"gpuLayers": 0}, "models": [
                {"id": "capture", "name": "capture", "path": str(model)}
            ]},
            "ollama": {"instances": [{"id": "mock", "baseUrl": f"http://127.0.0.1:{server.server_port}",
                                      "models": [{"name": "writer"}]}]},
        }
        (home / "settings.json").write_text(json.dumps(settings))
        env = dict(HOME=tmp, PATH=os.environ["PATH"], QT_CODING_AGENT_DIR=str(home),
                   QT_MEMORY_FORCE_CPU="1", GGML_VK_VISIBLE_DEVICES="", PI_OFFLINE="1")
        subprocess.run([cli, "--offline", "--no-session", "--no-extensions", "--model", "ollama:mock/writer",
                        "-p", "Project decision: always mark overdue inspections in amber to distinguish them from urgent red alerts."],
                       env=env, cwd=project, stdin=subprocess.DEVNULL, timeout=100, check=True)
        assert len(server.requests) == 1
        with sqlite3.connect(home / "memory/memory.sqlite3") as db:
            receipts = [json.loads(r[0]) for r in db.execute(
                "SELECT payload_json FROM session_events WHERE event_type='memory_capture_receipt'")]
            records = list(db.execute(
                "SELECT status, content, confidence FROM memories JOIN memory_tags ON id=memory_id WHERE tag='capture:model'"))
        print(json.dumps({"receipts": receipts, "proposals": records}, indent=2), flush=True)
        assert len(receipts) == 1
        receipt = receipts[0]
        assert receipt["model"] == "llama/capture" and receipt["isolated_agent"]
        assert receipt["prompt_version"] == "memory-capture-v1" and receipt["fallback"] == "none"
        assert 1 <= len(records) <= receipt["candidate_count"] <= 8
        assert all(status == "candidate" and confidence >= .6 for status, _, confidence in records)
        assert any("amber" in content.lower() for _, content, _ in records)
        server.shutdown()


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("model", type=Path)
    args = parser.parse_args()
    check(args.binary.resolve(strict=True), args.model.resolve(strict=True))
