"""Verify thread attribution, Git review and attachment on isolated Xvfb."""
import argparse
import csv
import importlib.util
import io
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
        data = {"total_credits": 50, "total_usage": 1} if self.path == "/credits" else [{"id": "test/model", "context_length": 32000}]
        self.wfile.write(json.dumps({"data": data}).encode())

    def do_POST(self):
        request = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        self.server.calls.append(request)
        turn = len(self.server.calls)
        self.send_response(200)
        self.send_header("Content-Type", "text/event-stream")
        self.end_headers()

        def send(delta, reason=None):
            body = {"choices": [{"index": 0, "delta": delta, "finish_reason": reason}]}
            self.wfile.write(("data: " + json.dumps(body) + "\n\n").encode())
            self.wfile.flush()

        send({"role": "assistant"})
        if turn == 1:
            args = {"path": "A.rs", "edits": [{"oldText": "two", "newText": "TWO"}]}
            send({"tool_calls": [{"index": 0, "type": "function", "id": "edit-a",
                                  "function": {"name": "edit", "arguments": json.dumps(args)}}]})
            send({}, "tool_calls")
        else:
            send({"content": "Review complete."})
            send({}, "stop")
        self.wfile.write(b"data: [DONE]\n\n")


def check(binary, output):
    output.mkdir(parents=True, exist_ok=True)
    with (tempfile.TemporaryDirectory() as tmp, private_display(60) as (display, d),
          ThreadingHTTPServer(("127.0.0.1", 0), Provider) as server):
        server.calls = []
        threading.Thread(target=server.serve_forever, daemon=True).start()
        root = Path(tmp)
        project, home = root / "project-first", root / "qt"
        project.mkdir()
        home.mkdir()

        def git(*args):
            subprocess.run(["git", "-C", project, *args], check=True, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)

        git("init")
        git("config", "user.name", "Fixture")
        git("config", "user.email", "fixture@example.invalid")
        (project / "A.rs").write_text("one\ntwo\nthree\n")
        (project / "B.rs").write_text("alpha\nbeta\n")
        git("add", ".")
        git("commit", "-m", "initial")
        (project / "B.rs").write_text("alpha\nBETA\n")
        (project / "untracked.txt").write_text("new")
        (home / "models.json").write_text(json.dumps({"providers": {
            "openrouter": {"apiKey": "fixture", "baseUrl": f"http://127.0.0.1:{server.server_port}"}
        }}))
        (home / "settings.json").write_text(json.dumps({
            "defaultProvider": "openrouter", "defaultModel": "test/model", "retry": {"enabled": False}
        }))
        env = dict(HOME=tmp, PATH=os.environ["PATH"], DISPLAY=display, QT_CODING_AGENT_DIR=str(home),
                   XDG_RUNTIME_DIR=tmp, WGPU_BACKEND="vulkan")
        with child([binary, "--cwd", project, "--no-extensions", "--model", "openrouter/test/model"],
                   env=env, cwd=project) as app:
            ui = Desktop(d, window(display, app))
            X.XResizeWindow(d, ui.win, 1320, 990)
            X.XFlush(d)
            time.sleep(1)

            def shot(name):
                time.sleep(.6)
                path = output / (name + ".png")
                subprocess.run(["import", "-display", display, "-window", hex(ui.win), path], check=True)
                return path

            def locate(label, editor=False):
                path = shot("locator")
                tsv = subprocess.check_output(["tesseract", path, "stdout", "tsv"], stderr=subprocess.DEVNULL, text=True)
                words = list(csv.DictReader(io.StringIO(tsv), delimiter="\t"))
                wanted = label.lower().split()
                for i in range(len(words) - len(wanted) + 1):
                    if [w["text"].lower().strip(".,") for w in words[i:i+len(wanted)]] == wanted:
                        w = words[i]
                        if editor and not 700 < int(w["left"]) < 930:
                            continue
                        return int(w["left"]) + int(w["width"]) // 2, int(w["top"]) + int(w["height"]) // 2
                raise AssertionError(f"Missing {label} in {path}")

            def click(label):
                ui.click(*locate(label))
                time.sleep(.4)

            def type_text(text):
                for ch in text:
                    ui.key({" ": "space", ".": "period", "/": "slash"}.get(ch, ch))
                    time.sleep(.015)

            def wait_calls(count):
                for _ in range(100):
                    if len(server.calls) >= count:
                        return
                    time.sleep(.2)
                raise AssertionError("Provider request timed out")

            ui.click(1036, 105)
            time.sleep(.5)
            ui.click(1100, 850)
            type_text("Edit A")
            ui.key("Return")
            wait_calls(2)
            for _ in range(50):
                if (project / "A.rs").read_text() == "one\nTWO\nthree\n":
                    break
                time.sleep(.2)
            assert (project / "A.rs").read_text() == "one\nTWO\nthree\n"
            assert (project / "B.rs").read_text() == "alpha\nBETA\n"
            ui.click(56, 215)
            time.sleep(1)
            ui.click(*locate("Review", editor=True))
            click("Thread changes")
            shot("thread")
            click("Attach diff")
            ui.click(*locate("Review", editor=True))
            click("Working tree")
            shot("working")
            ui.click(318, 199)
            time.sleep(.6)
            shot("opened")
            ui.key("Home")
            time.sleep(.3)
            ui.key("x")
            time.sleep(.3)
            ui.key("s", "Control_L")
            for _ in range(30):
                if (project / "A.rs").read_text().splitlines()[1].startswith("x"):
                    break
                time.sleep(.2)
            assert (project / "A.rs").read_text().splitlines() == ["one", "xTWO", "three"], "Open file missed changed line"
            click("Chat")
            time.sleep(.6)
            ui.click(1100, 850)
            type_text("Review attached diff")
            ui.key("Return")
            wait_calls(3)
            payload = json.dumps(server.calls[-1]["messages"])
            assert "+TWO" in payload and "Diff" in payload, "Selected diff missing from provider request"
            assert "BETA" not in payload, "Unrelated external change leaked into request"
            (output / "request.json").write_text(json.dumps(server.calls[-1], indent=2))
        server.shutdown()
    print(f"Verified change review on {fingerprint(binary)}; evidence in {output}")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("output", type=Path)
    args = parser.parse_args()
    check(args.binary.resolve(strict=True), args.output.resolve())
