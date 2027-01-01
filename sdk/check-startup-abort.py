"""Verify queued startup prompts on a private Xvfb desktop and loopback provider."""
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
        self.wfile.write(b'{"data":[{"id":"test/model","context_length":32000}]}')

    def do_POST(self):
        self.server.requests.append(json.loads(self.rfile.read(int(self.headers["Content-Length"]))))
        self.send_response(200)
        self.send_header("Content-Type", "text/event-stream")
        self.end_headers()
        try:
            self.wfile.write(b'data: {"choices":[{"index":0,"delta":{"role":"assistant","content":"Working"}}]}\n\n')
            self.wfile.flush()
            self.server.release.wait(30)
            self.wfile.write(b'data: {"choices":[{"index":0,"delta":{},"finish_reason":"stop"}]}\n\ndata: [DONE]\n\n')
        except (BrokenPipeError, ConnectionResetError):
            pass


def check(binary, out, stop_xy, command, switch, resources):
    out.mkdir(parents=True, exist_ok=True)
    with (tempfile.TemporaryDirectory() as tmp, private_display(60) as (display, d),
          ThreadingHTTPServer(("127.0.0.1", 0), Provider) as server):
        server.requests = []
        server.release = threading.Event()
        threading.Thread(target=server.serve_forever, daemon=True).start()
        root = Path(tmp)
        home, project = root / "agent", root / "project-first"
        home.mkdir()
        project.mkdir()
        (home / "models.json").write_text(json.dumps({"providers": {"openrouter": {
            "apiKey": "fixture", "baseUrl": f"http://127.0.0.1:{server.server_port}"}}}))
        (home / "settings.json").write_text(json.dumps({"defaultProvider": "openrouter",
            "defaultModel": "test/model", "retry": {"enabled": False}}))
        env = dict(HOME=tmp, PATH=os.environ["PATH"], DISPLAY=display, QT_CODING_AGENT_DIR=str(home),
                   XDG_RUNTIME_DIR=tmp, WGPU_BACKEND="vulkan")
        args = []
        if command:
            extension = root / "hold.rhai"
            extension.write_text("""
                fn activate() { registerCommand("hold", "Wait for the author", "Test command"); }
                fn command_hold(args) {
                    ctx::ui::confirm(#{title: "Startup checkpoint", message: "Wait for the author"});
                    #{ text: "Released" }
                }
            """)
            args = ["--extension", extension, "/hold"]
        lines = ["FIRST-STARTUP-MARKER", *(["/new"] if switch else []), "SECOND-STARTUP-MARKER"]
        if resources:
            (home / "prompts").mkdir()
            (home / "prompts/cue.md").write_text("Template cue: $1")
            skill = home / "skills/harbor"
            skill.mkdir(parents=True)
            (skill / "SKILL.md").write_text(
                "---\nname: harbor\ndescription: Harbor test\n---\nSkill cue: beacon."
            )
            lines = [
                "/cue FIRST-STARTUP-MARKER",
                "!printf PORTSIDE; printf one >order.txt",
                "!!printf STARBOARD; printf two >>order.txt",
                "/skill:harbor SECOND-STARTUP-MARKER",
            ]
        with child([binary, "--cwd", project, "--model", "openrouter/test/model", *args,
                    *lines], env=env, cwd=project) as app:
            ui = Desktop(d, window(display, app))
            def shot(name):
                time.sleep(.5)
                subprocess.run(["import", "-display", display, "-window", hex(ui.win), str(out / (name + ".png"))], check=True)
            if command:
                time.sleep(3)
                shot("holding")
                text = subprocess.check_output(["tesseract", out / "holding.png", "stdout"], text=True)
                assert "checkpoint" in text.lower() or "wait for the author" in text.lower(), text
                assert not server.requests, "Startup skipped the extension"
                ui.key("Escape")
            for _ in range(200):
                if server.requests:
                    break
                time.sleep(.1)
            assert len(server.requests) == 1
            if command or switch or resources:
                time.sleep(1)
                assert len(server.requests) == 1
                if resources:
                    assert not (project / "order.txt").exists()
                server.release.set()
                for _ in range(200):
                    if len(server.requests) >= 2:
                        break
                    time.sleep(.1)
                shot("released")
                assert len(server.requests) == 2, server.requests
                for request, marker in zip(server.requests, ["FIRST", "SECOND"]):
                    users = [m["content"] for m in request["messages"] if m["role"] == "user"]
                    assert marker + "-STARTUP-MARKER" in json.dumps(users[-1]), users
                    if switch and marker == "SECOND":
                        assert "FIRST-STARTUP-MARKER" not in json.dumps(users), users
            else:
                ui.click(1036, 105)
                shot("running")
                ui.click(*map(int, stop_xy.split(",")))
                time.sleep(2)
                server.release.set()
                time.sleep(3)
                shot("aborted")
                assert len(server.requests) == 1, "Second prompt was dispatched after abort"
            (out / "requests.json").write_text(json.dumps(server.requests, indent=2))
            users = [m["content"] for m in server.requests[0]["messages"] if m["role"] == "user"]
            assert "FIRST-STARTUP-MARKER" in json.dumps(users)
            assert "SECOND-STARTUP-MARKER" not in json.dumps(users)
            if resources:
                assert (project / "order.txt").read_text() == "onetwo"
                first, second = [json.dumps(request["messages"]) for request in server.requests]
                assert "Template cue: FIRST-STARTUP-MARKER" in first
                assert "Skill cue: beacon." in second
                assert "PORTSIDE" in second and "STARBOARD" not in second
            if switch:
                sessions = list(home.rglob("*.jsonl"))
                contents = [p.read_text() for p in sessions]
                assert any("FIRST-STARTUP-MARKER" in s and "SECOND-STARTUP-MARKER" not in s for s in contents), sessions
                assert any("SECOND-STARTUP-MARKER" in s and "FIRST-STARTUP-MARKER" not in s for s in contents), sessions
        server.shutdown()
    print(f"{fingerprint(binary)} startup queue passed")


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("binary", type=Path)
    p.add_argument("output", type=Path)
    modes = p.add_mutually_exclusive_group(required=True)
    modes.add_argument("--stop-xy")
    modes.add_argument("--command", action="store_true")
    modes.add_argument("--switch", action="store_true")
    modes.add_argument("--resources", action="store_true")
    a = p.parse_args()
    check(a.binary.resolve(strict=True), a.output.resolve(), a.stop_xy, a.command, a.switch, a.resources)
