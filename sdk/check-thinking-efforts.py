"""Exercise OpenRouter effort choices in an isolated desktop and loopback provider."""
import argparse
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

from qt_xvfb import Desktop, child, fingerprint, private_display, window

MODELS = [
    {"id": "example/adjustable", "reasoning": {"mandatory": True, "default_enabled": True,
                                               "supported_efforts": ["high", "low", "none"]}},
    {"id": "example/fixed", "reasoning": {"mandatory": True, "default_enabled": True}},
    {"id": "example/optional", "reasoning": {"mandatory": False, "default_enabled": True,
                                             "supported_efforts": ["high", "none"]}},
]


class Fixture(BaseHTTPRequestHandler):
    def do_GET(self):
        if self.path.startswith("/models"):
            data = {"data": MODELS}
        elif self.path.startswith("/credits"):
            data = {"data": {"total_credits": 40, "total_usage": 1}}
        else:
            self.send_error(404)
            return
        self.send_response(200)
        self.end_headers()
        self.wfile.write(json.dumps(data).encode())

    def do_POST(self):
        assert self.path == "/chat/completions"
        body = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        self.server.requests.append(body)
        self.send_response(200)
        self.send_header("Content-Type", "text/event-stream")
        self.end_headers()
        event = {"choices": [{"index": 0, "delta": {"content": "Fixture reply"}, "finish_reason": "stop"}]}
        self.wfile.write(("data: " + json.dumps(event) + "\n\ndata: [DONE]\n\n").encode())

    def log_message(self, *args):
        pass


def check(binary, out):
    out.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory() as tmp, private_display(60) as (display, d), \
            ThreadingHTTPServer(("127.0.0.1", 0), Fixture) as server:
        server.requests = []
        threading.Thread(target=server.serve_forever, daemon=True).start()
        try:
            for model, expected, select in [
                ("adjustable", {"high", "low"}, "high"),
                ("fixed", {"default"}, None),
                ("optional", {"off", "high"}, "off"),
            ]:
                root = Path(tmp) / model
                home, project = root / "home", root / "project-first"
                home.mkdir(parents=True)
                project.mkdir()
                (home / "models.json").write_text(json.dumps({"providers": {"openrouter": {
                    "apiKey": "dummy", "baseUrl": f"http://127.0.0.1:{server.server_port}"}}}))
                env = dict(HOME=str(root), PATH=os.environ["PATH"], QT_CODING_AGENT_DIR=str(home),
                           DISPLAY=display, XDG_RUNTIME_DIR=str(root), WGPU_BACKEND="vulkan")
                with child([binary, "--cwd", project, "--no-extensions", "--model",
                            f"openrouter/example/{model}", "Inspect"], env=env, cwd=root) as app:
                    ui = Desktop(d, window(display, app))

                    def capture(label):
                        time.sleep(1)
                        path = out / f"{model}-{label}.png"
                        subprocess.run(["import", "-display", display, "-window", hex(ui.win), path], check=True)
                        data = subprocess.check_output(["tesseract", path, "stdout", "tsv"],
                                                       text=True, stderr=subprocess.DEVNULL)
                        sparse = subprocess.check_output(["tesseract", path, "stdout", "--psm", "11", "tsv"],
                                                         text=True, stderr=subprocess.DEVNULL)
                        data += "\n" + "\n".join(sparse.splitlines()[1:])
                        return {r["text"].lower(): (int(r["left"]) + int(r["width"]) // 2,
                                                  int(r["top"]) + int(r["height"]) // 2)
                                for r in csv.DictReader(io.StringIO(data), delimiter="\t")
                                if int(r["left"]) > 930 and r["text"]}

                    deadline = time.monotonic() + 15
                    while not any(r["model"] == f"example/{model}" for r in server.requests):
                        assert time.monotonic() < deadline, f"initial request missing: {model}"
                        time.sleep(.1)
                    ui.click(1054, 746)
                    for key in ("slash", *"thinking"):
                        ui.key(key)
                        time.sleep(.04)
                    ui.key("Return")
                    words = capture("choices")
                    levels = {"off", "default", "minimal", "low", "medium", "high", "xhigh", "max"}
                    found = levels.intersection(words)
                    assert found == expected, (model, found, expected)
                    if select:
                        ui.click(*words[select])
                        time.sleep(.4)
                    ui.click(1152, 66)  # Close Settings and return to Companion.
                    time.sleep(.5)
                    ui.click(1036, 105)
                    ui.click(1054, 746)
                    for key in "confirm":
                        ui.key(key)
                    count = len(server.requests)
                    ui.key("Return")
                    deadline = time.monotonic() + 15
                    while len(server.requests) <= count:
                        # The request can arrive immediately after Return.
                        if server.requests[-1].get("model") == f"example/{model}" and \
                                "confirm" in str(server.requests[-1].get("messages")):
                            break
                        assert time.monotonic() < deadline, f"confirmation missing: {model}"
                        time.sleep(.1)
                    request = server.requests[-1]
                    assert request["model"] == f"example/{model}"
                    effort = request.get("reasoning", {}).get("effort", request.get("reasoning_effort"))
                    assert effort == ({"adjustable": "high", "fixed": None, "optional": "none"}[model]), (model, request)
                    capture("selected")
            (out / "requests.json").write_text(json.dumps(server.requests, indent=2))
            print(f"{fingerprint(binary)} effort choices and payloads verified")
        finally:
            server.shutdown()


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("binary", type=Path)
    parser.add_argument("out", type=Path)
    args = parser.parse_args()
    check(args.binary.resolve(strict=True), args.out.resolve())
