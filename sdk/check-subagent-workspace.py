"""Exercise the Subagents panel against a loopback provider on private X11."""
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

from qt_xvfb import Desktop, X, child, fingerprint, private_display, window


class Provider(BaseHTTPRequestHandler):
    def do_GET(self):
        self.send_response(200)
        self.end_headers()
        self.wfile.write(json.dumps({"data": [{"id": "test/model"}, {"id": "test/alternate"}]}).encode())

    def do_POST(self):
        body = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        self.server.requests.append(body)
        self.send_response(200)
        self.send_header("Content-Type", "text/event-stream")
        self.end_headers()
        try:
            self.wfile.write(b'data: {"choices":[{"index":0,"delta":{"role":"assistant","content":"Fixture result"}}]}\n\n')
            self.wfile.flush()
            self.server.release.wait(15)
            self.wfile.write(b'data: {"choices":[{"index":0,"delta":{},"finish_reason":"stop"}]}\n\ndata: [DONE]\n\n')
        except (BrokenPipeError, ConnectionResetError):
            pass


def check(binary, cli, output):
    output.mkdir(parents=True, exist_ok=True)
    with (tempfile.TemporaryDirectory() as tmp, private_display(60) as (display, d),
          ThreadingHTTPServer(("127.0.0.1", 0), Provider) as server):
        server.requests = []
        server.release = threading.Event()
        server.release.set()
        threading.Thread(target=server.serve_forever, daemon=True).start()
        root = Path(tmp)
        home, project = root / "home", root / "project-first"
        home.mkdir()
        (project / ".agents" / "agents").mkdir(parents=True)
        (project / ".agents" / "agents" / "fixture.md").write_text(
            "---\nname: fixture\ndescription: Fixture reviewer\ntools: []\n---\nReview the supplied task.\n")
        (home / "models.json").write_text(json.dumps({"providers": {"openrouter": {
            "apiKey": "fixture", "baseUrl": f"http://127.0.0.1:{server.server_port}",
            "models": [{"id": "test/model"}, {"id": "test/alternate"}]}}}))
        (home / "projects.json").write_text(json.dumps({"projects": [{
            "path": str(project), "name": "project-first",
            "subagents": [{"name": "fixture", "model": ""}]
        }]}))
        (home / "settings.json").write_text(json.dumps({
            "defaultProvider": "openrouter", "defaultModel": "test/model", "retry": {"enabled": False}}))
        env = dict(HOME=tmp, PATH=os.environ["PATH"], DISPLAY=display, QT_CODING_AGENT_DIR=str(home),
                   QT_SUBAGENT_EXECUTABLE=str(cli), XDG_RUNTIME_DIR=tmp, WGPU_BACKEND="vulkan")
        with child([binary, "--cwd", project, "--model", "openrouter/test/model"], env=env, cwd=project) as app:
            ui = Desktop(d, window(display, app))
            X.XResizeWindow(d, ui.win, 1320, 990)
            X.XFlush(d)
            time.sleep(1)
            ui.click(1036, 105)

            def type_text(text):
                for ch in text:
                    if ch == "/":
                        ui.key("slash")
                    elif ch == " ":
                        ui.key("space")
                    elif ch == "_":
                        ui.key("minus", "Shift_L")
                    else:
                        ui.key(ch)
                    time.sleep(.025)

            def capture(name):
                time.sleep(.8)
                path = output / (name + ".png")
                subprocess.run(["import", "-display", display, "-window", hex(ui.win), path], check=True)
                return subprocess.check_output(["tesseract", path, "stdout", "--psm", "11"],
                                               stderr=subprocess.DEVNULL, text=True)

            def click_word(word, *, right=True, offset_y=0):
                for _ in range(5):
                    path = output / "probe.png"
                    subprocess.run(["import", "-display", display, "-window", hex(ui.win), path], check=True)
                    tsv = subprocess.check_output(["tesseract", path, "stdout", "--psm", "11", "tsv"],
                                                  stderr=subprocess.DEVNULL, text=True)
                    matches = [row for row in csv.DictReader(io.StringIO(tsv), delimiter="\t")
                               if row["text"].strip().lower() == word.lower()
                               and (word != "Task" or int(row["top"]) > 300)
                               and (not right or int(row["left"]) > 930)]
                    if matches:
                        row = matches[0] if word == "Task" else matches[-1]
                        ui.click(int(row["left"]) + int(row["width"]) // 2,
                                 int(row["top"]) + int(row["height"]) // 2 + offset_y)
                        time.sleep(.5)
                        return int(row["left"]), int(row["top"])
                    time.sleep(.5)
                raise AssertionError(f"Could not find {word}")

            ui.click(35, 25)
            time.sleep(.5)
            click_word("SSH", right=False)
            capture("projects")
            click_word("Settings", right=False)
            click_word("Subagents", right=False)
            capture("project-settings")
            click_word("Choose", right=False)
            capture("model-menu")
            if os.environ.get("QT_SUBAGENT_MODEL_PROBE"):
                return
            ui.click(420, 213)
            time.sleep(.5)
            click_word("Save", right=False)
            time.sleep(1)
            saved = json.loads((home / "projects.json").read_text())
            assert saved["projects"][0]["subagents"][0]["model"] == "openrouter/test/alternate", saved
            capture("project-saved")
            ui.click(1000, 65)
            time.sleep(.5)
            ui.click(1036, 105)
            time.sleep(.5)
            ui.click(1100, 850)
            type_text("/subagent")
            ui.key("Return")
            text = capture("panel")
            assert "Inspect a role" in text, text
            ui.click(1020, 145)
            time.sleep(1)
            ui.click(1000, 205)
            text = capture("project-roles")
            assert "fixture" in text.lower(), text
            ui.click(1000, 234)
            text = capture("role-details")
            assert "Fixture reviewer" in text or "Fixture Reviewer" in text, text
            click_word("Task")
            type_text("Review beacon")
            text = capture("task")
            click_word("trust")
            click_word("request")
            text = capture("review")
            assert "Exact request" in text, text
            click_word("Cancel", offset_y=-30)
            for _ in range(150):
                if server.requests:
                    break
                time.sleep(.1)
            text = capture("result")
            assert len(server.requests) == 1, (server.requests, text)
            assert "review beacon" in json.dumps(server.requests).lower(), server.requests
            assert server.requests[0]["model"] == "test/alternate", server.requests[0]
            ui.click(1050, 175)
            capture("parallel")
            x, y = click_word("Add")
            ui.click(x, y)
            time.sleep(.5)
            ui.click(x, y + 28)
            time.sleep(.5)
            ui.click(x, y + 40)
            type_text("Second beacon")
            click_word("trust")
            click_word("request")
            capture("parallel-review")
            click_word("Cancel", offset_y=-30)
            for _ in range(150):
                if len(server.requests) >= 3:
                    break
                time.sleep(.1)
            assert len(server.requests) == 3, server.requests
            time.sleep(2)
            click_word("Chain")
            click_word("trust")
            click_word("request")
            capture("chain-review")
            click_word("Cancel", offset_y=-30)
            for _ in range(150):
                if len(server.requests) >= 5:
                    break
                time.sleep(.1)
            assert len(server.requests) == 5, server.requests
            time.sleep(3)
            click_word("trust")
            click_word("request")
            server.release.clear()
            click_word("Cancel", offset_y=-30)
            for _ in range(150):
                if len(server.requests) >= 6:
                    break
                time.sleep(.1)
            assert len(server.requests) == 6, server.requests
            click_word("Cancel")
            server.release.set()
            text = capture("cancelled")
            assert "cancelled" in text.lower(), text
            assert all(request["model"] == "test/alternate" for request in server.requests)
        server.shutdown()
    print(f"Binary {fingerprint(binary)}; screenshots in {output}")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("cli", type=Path)
    parser.add_argument("output", type=Path)
    args = parser.parse_args()
    check(args.binary.resolve(strict=True), args.cli.resolve(strict=True), args.output.resolve())
