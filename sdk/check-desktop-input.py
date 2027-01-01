"""Exercise desktop composer hooks and real request payloads on a private X11 display."""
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
        data = [{"id": "test/model", "context_length": 32000,
                 "architecture": {"input_modalities": ["text", "image"]}}]
        if self.path == "/credits":
            data = {"total_credits": 50, "total_usage": 7.25}
        self.send_response(200)
        self.send_header("Content-Type", "application/json")
        self.end_headers()
        self.wfile.write(json.dumps({"data": data}).encode())

    def do_POST(self):
        assert self.path == "/chat/completions"
        request = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        self.server.turns.append([m["content"] for m in request["messages"] if m["role"] == "user"])
        self.send_response(200)
        self.send_header("Content-Type", "text/event-stream")
        self.end_headers()
        self.wfile.write(b'data: {"choices":[{"index":0,"delta":{"role":"assistant","content":"Reading"}}]}\n\n')
        self.wfile.flush()
        self.server.ready.wait(25)
        self.wfile.write(b'data: {"choices":[{"index":0,"delta":{},"finish_reason":"stop"}]}\n\ndata: [DONE]\n\n')


def check(binary, out, queue_keys=False):
    out.mkdir(parents=True, exist_ok=True)
    with (tempfile.TemporaryDirectory() as tmp, private_display(60) as (display, d),
          ThreadingHTTPServer(("127.0.0.1", 0), Provider) as server):
        server.turns = []
        server.ready = threading.Event()
        threading.Thread(target=server.serve_forever, daemon=True).start()
        root = Path(tmp)
        home = root / "agent"
        home.mkdir()
        env = dict(HOME=tmp, PATH=os.environ["PATH"], DISPLAY=display, QT_CODING_AGENT_DIR=str(home),
                   XDG_RUNTIME_DIR=tmp, WGPU_BACKEND="vulkan")
        base = f"http://127.0.0.1:{server.server_port}"
        (home / "models.json").write_text(json.dumps({"providers": {
            "openrouter": {"apiKey": "fixture", "baseUrl": base}
        }}))
        (home / "settings.json").write_text(json.dumps({
            "defaultProvider": "openrouter", "defaultModel": "test/model", "retry": {"enabled": False}
        }))
        extension = root / "input.rhai"
        extension.write_text('''
            fn activate() { on("input", "check_input"); }
            fn check_input(e) {
                if e.text == "consume" { return #{ action: "handled" }; }
                if e.text == "transform" && e.source == "interactive" {
                    return #{ action: "transform", text: "changed @hook.md" };
                }
                #{ action: "continue" }
            }
        ''')
        project = root / "project-first"
        project.mkdir()
        (root / "outside.md").write_text("PRIVATE-OUTSIDE")
        (project / "escape.md").symlink_to(root / "outside.md")
        for name, text in [("notes.md", "FIRST-BEACON"), ("watch list.md", "STEER-CABIN"),
                           ("bell.md", "FOLLOW-BELL"), ("hook.md", "HOOK-GATE")]:
            (project / name).write_text(text)
        subprocess.run(["convert", "-size", "8x8", "xc:teal", project / "mark.png"], check=True)

        def launch(cwd, *args):
            return child([binary, "--cwd", cwd, "--model", "openrouter/test/model",
                          "--extension", extension, *args], env=env, cwd=cwd)

        def open_chat(app):
            ui = Desktop(d, window(display, app))
            time.sleep(1)
            ui.click(1036, 105)
            return ui

        def shot(name):
            time.sleep(.55)
            subprocess.run(["import", "-display", display, "-window", hex(ui.win), out / (name + ".png")], check=True)

        def send(message, follow=False):
            ui.click(1039, 749)
            for c in message:
                if c == '@':
                    ui.key("2", "Shift_L")
                elif c == '"':
                    ui.key("apostrophe", "Shift_L")
                else:
                    ui.key({" ": "space", ".": "period", "/": "slash"}.get(c, c))
                time.sleep(.035)
            time.sleep(.25)
            if follow and queue_keys:
                ui.click(592, 552)
                ui.key("Return", "Alt_L")
            elif follow:
                ui.click(1027, 813)
            else:
                ui.key("Return")
            time.sleep(.55)

        def verify(n, marker):
            for _ in range(80):
                if len(server.turns) >= n:
                    break
                time.sleep(.1)
            (out / "turns.json").write_text(json.dumps(server.turns, indent=2))
            assert len(server.turns) == n, (n, server.turns)
            body = json.dumps(server.turns[-1][-1])
            assert body.count(marker) == 1, (marker, body)
            assert "PRIVATE-OUTSIDE" not in json.dumps(server.turns)
            return body

        with launch(project) as app:
            ui = open_chat(app)
            send("consume")
            shot("handled")
            assert not server.turns, server.turns
            send("check @notes.md @./notes.md @person @missing.md")
            first = verify(1, "FIRST-BEACON")
            assert "@person @missing.md" in first
            send('steer @"watch list.md"')
            shot("steered")
            send("later @bell.md", follow=True)
            shot("queued")
            if queue_keys:
                ui.key("Up", "Alt_L")
                shot("dequeued")
                assert len(server.turns) == 1
                # Resubmit the restored draft with no retyping. Previously
                # the expanded bytes were shown and sent twice.
                (project / "bell.md").write_text("NEW-BELL")
                ui.key("Return", "Alt_L")
                shot("requeued")
                server.ready.set()
                body = verify(2, "NEW-BELL")
                assert body.count("STEER-CABIN") == 1 and "FOLLOW-BELL" not in body, body
                print(f"{fingerprint(binary)} keyboard dequeue and fresh file expansion verified")
                return
            server.ready.set()
            time.sleep(2)
            verify(3, "FOLLOW-BELL")
            assert json.dumps(server.turns[1][-1]).count("STEER-CABIN") == 1
            send("transform")
            verify(4, "HOOK-GATE")
            send("image @mark.png")
            shot("image")
            verify(5, "data:image/png;base64,")
            send("blocked @escape.md")
            shot("blocked")
            assert len(server.turns) == 5
        with launch(project, "@notes.md", "startup") as app:
            ui = open_chat(app)
            verify(6, "FIRST-BEACON")
        other = root / "other" / "project-first"
        other.mkdir(parents=True)
        (other / "notes.md").write_text("SECOND-BEACON")
        (other / "a.md").write_text("Only this passage @secret.md")
        (other / "secret.md").write_text("NEVER-IN-EXCERPT")
        with launch(other) as app:
            ui = open_chat(app)
            send("read @notes.md")
            assert "FIRST-BEACON" not in verify(7, "SECOND-BEACON")
            ui.click(1021, 149)
            shot("scope")
            ui.click(1079, 197)
            shot("restriction")
            ui.click(51, 216)
            time.sleep(.6)
            ui.click(465, 199)
            ui.key("a", "Control_L")
            time.sleep(.35)
            ui.click(1035, 104)
            shot("excerpt")
            ui.click(1162, 149)
            shot("prepare")
            ui.click(974, 282)
            shot("review")
            ui.click(958, 811)
            excerpt = verify(8, "Only this passage @secret.md")
            assert "Review this passage" in excerpt and "NEVER-IN-EXCERPT" not in json.dumps(server.turns)
            assert "<file " not in excerpt
        server.shutdown()
        print(f"{fingerprint(binary)} verified {len(server.turns)} loopback requests")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--queue-keys", action="store_true")
    args = parser.parse_args()
    check(args.binary.resolve(strict=True), args.output.resolve(), args.queue_keys)
