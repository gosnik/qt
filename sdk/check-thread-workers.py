"""Probe desktop Threads while model-invoked subagents run on private X11."""
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import threading
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from qt_xvfb import Desktop, child, private_display, window


class Provider(BaseHTTPRequestHandler):
    def do_GET(self):
        self.send_response(200)
        self.end_headers()
        self.wfile.write(b'{"data":[{"id":"test/model"}]}')

    def do_POST(self):
        body = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        with self.server.lock:
            self.server.requests.append(body)
        msgs = body["messages"]
        last_user = max(i for i, m in enumerate(msgs) if m["role"] == "user")
        tool_result = any(m["role"] == "tool" for m in msgs[last_user + 1:]) or "subagent_complete" in str(msgs[last_user].get("content", ""))
        # The role system prompt distinguishes child agents from the parent.
        system = str(msgs[0].get("content", ""))
        child_agent = "Review the supplied task." in system
        text = str([m.get("content") for m in msgs if m["role"] == "user"][-1])
        self.send_response(200)
        self.send_header("Content-Type", "text/event-stream")
        self.end_headers()
        def emit(obj):
            self.wfile.write(("data: " + json.dumps(obj) + "\n\n").encode())
            self.wfile.flush()
        try:
            if child_agent:
                with self.server.lock:
                    self.server.children += 1
                self.server.child_started.set()
                self.server.release.wait(45)
                emit({"choices": [{"delta": {"content": "Worker complete"}}]})
            elif not tool_result:
                args = ({"agent": "fixture", "task": "Persistent beacon", "action": "spawn",
                         "agentScope": "project", "confirmProjectAgents": False}
                        if "persistent" in text.lower() else
                        {"tasks": [{"agent": "fixture2", "task": "Parallel beacon one"},
                                   {"agent": "fixture3", "task": "Parallel beacon two"}],
                         "agentScope": "project", "confirmProjectAgents": False})
                emit({"choices": [{"delta": {"tool_calls": [{"index": 0, "id": "call_" + str(len(self.server.requests)),
                      "type": "function", "function": {"name": "subagent", "arguments": json.dumps(args)}}]}}]})
                emit({"choices": [{"delta": {}, "finish_reason": "tool_calls"}]})
            else:
                emit({"choices": [{"delta": {"content": "Parent complete"}}]})
            emit({"choices": [{"delta": {}, "finish_reason": "stop"}]})
            self.wfile.write(b"data: [DONE]\n\n")
        except (BrokenPipeError, ConnectionResetError):
            pass

    def log_message(self, *args):
        pass


def main(binary, cli, out, switch=False):
    out.mkdir(parents=True, exist_ok=True)
    with (tempfile.TemporaryDirectory() as tmp, private_display(60) as (display, d),
          ThreadingHTTPServer(("127.0.0.1", 0), Provider) as server):
        server.requests = []
        server.children = 0
        server.lock = threading.Lock()
        server.release = threading.Event()
        server.child_started = threading.Event()
        threading.Thread(target=server.serve_forever, daemon=True).start()
        root = Path(tmp)
        home, project = root / "home", root / "project-first"
        home.mkdir()
        agents = project / ".agents" / "agents"
        agents.mkdir(parents=True)
        for role in ("fixture", "fixture2", "fixture3"):
            (agents / (role + ".md")).write_text("---\nname: " + role + "\ndescription: Fixture reviewer\ntools: []\n---\nReview the supplied task.\n")
        (home / "models.json").write_text(json.dumps({"providers": {"openrouter": {
            "apiKey": "fixture", "baseUrl": f"http://127.0.0.1:{server.server_port}",
            "models": [{"id": "test/model"}]}}}))
        (home / "projects.json").write_text(json.dumps({"projects": [{"path": str(project), "name": "project-first",
            "subagents": [{"name": "fixture", "model": ""}]}]}))
        (home / "settings.json").write_text(json.dumps({"defaultProvider": "openrouter", "defaultModel": "test/model",
                                                         "retry": {"enabled": False}}))
        env = dict(HOME=tmp, PATH=os.environ["PATH"], DISPLAY=display, QT_CODING_AGENT_DIR=str(home),
                   QT_SUBAGENT_EXECUTABLE=str(cli), XDG_RUNTIME_DIR=tmp, WGPU_BACKEND="vulkan")
        with child([binary, "--cwd", project, "--model", "openrouter/test/model"], env=env, cwd=project) as app:
            ui = Desktop(d, window(display, app))
            time.sleep(1)
            ui.click(1036, 105)
            def shot(name):
                time.sleep(.8)
                subprocess.run(["import", "-display", display, "-window", hex(ui.win), out / (name + ".png")], check=True)
            def send(text):
                ui.click(1100, 749)
                for ch in text:
                    ui.key("space" if ch == " " else ch)
                    time.sleep(.04)
                ui.key("Return")
            for label in ("persistent", "parallel"):
                server.release.clear()
                server.child_started.clear()
                with server.lock:
                    server.children = 0
                send(label + " beacon")
                if not server.child_started.wait(20):
                    shot(label + "-blocked")
                    raise RuntimeError(f"No child request for {label}; requests={len(server.requests)}")
                deadline = time.monotonic() + 15
                expected = 1 if label == "persistent" else 2
                while server.children < expected and time.monotonic() < deadline:
                    time.sleep(.1)
                assert server.children == expected, (label, server.children)
                shot(label + "-running")
                if switch and label == "persistent":
                    def read_shot(name):
                        shot(name)
                        image = subprocess.check_output(
                            ["convert", out / (name + ".png"), "-crop", "390x740+930+95", "png:-"])
                        return subprocess.check_output(
                            ["tesseract", "stdin", "stdout"], input=image,
                            stderr=subprocess.DEVNULL).decode()
                    # New thread B must remain untouched while A's worker finishes.
                    ui.click(170, 65)
                    time.sleep(.5)
                    ui.click(65, 105)
                    time.sleep(.8)
                    ui.click(1100, 749)
                    for ch in "unsubmitted draft":
                        ui.key("space" if ch == " " else ch)
                        time.sleep(.04)
                    text = read_shot("switch-b-draft")
                    assert "unsubmitted" in text, text
                    server.release.set()
                    deadline = time.monotonic() + 20
                    def delivered():
                        with server.lock:
                            return any("subagent_complete" in str(r["messages"]) and
                                       "persistent beacon" in str(r["messages"])
                                       for r in server.requests)
                    while not delivered() and time.monotonic() < deadline:
                        time.sleep(.2)
                    assert delivered(), "No completion delivered to the original parent"
                    text = read_shot("switch-b-delivered")
                    assert "unsubmitted" in text, text
                    assert "Parent complete" not in text and "Worker complete" not in text, text
                    assert "persistent beacon" not in text, text
                    ui.click(170, 65)
                    time.sleep(.6)
                    ui.click(110, 230)
                    text = read_shot("switch-a-delivered")
                    assert "persistent beacon" in text and "Parent complete" in text, text
                    assert "unsubmitted" not in text, text
                    ui.click(170, 65)
                    time.sleep(.5)
                    ui.click(65, 198)  # Return to the unsent thread B.
                    text = read_shot("switch-b-returned")
                    assert "unsubmitted" in text and "Parent complete" not in text, text
                    ui.click(170, 65)
                    time.sleep(.5)
                    ui.click(110, 230)
                    time.sleep(.5)
                    ui.click(1036, 105)
                    time.sleep(.5)
                    continue
                # Inspect the same parent before and after folding the children.
                ui.click(170, 65)
                time.sleep(.5)
                shot(label + "-folded")
                ui.click(30, 280)
                shot(label + "-expanded")
                ui.click(30, 280)
                shot(label + "-closed")
                server.release.set()
                time.sleep(3)
                shot(label + "-finished")
                ui.click(1036, 105)
                time.sleep(.5)
            (out / "requests.json").write_text(json.dumps(server.requests, indent=2))
        server.shutdown()


if __name__ == "__main__":
    import argparse
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("cli", type=Path)
    parser.add_argument("out", type=Path)
    parser.add_argument("--switch", action="store_true")
    args = parser.parse_args()
    main(args.binary.resolve(), args.cli.resolve(), args.out.resolve(), args.switch)
