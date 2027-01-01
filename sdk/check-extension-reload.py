#!/usr/bin/env python3
"""Exercise extension generation isolation across two live threads on private Xvfb."""
import argparse
import json
import os
from pathlib import Path
import subprocess as sp
import sys
import tempfile
import threading
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

from qt_novelist import copy
from qt_xvfb import Desktop, X, child, fingerprint, private_display, window


class Provider(BaseHTTPRequestHandler):
    def do_GET(self):
        self.send_response(200)
        self.end_headers()
        self.wfile.write(b'{"data":[]}')

    def do_POST(self):
        payload = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        users = [m["content"] for m in payload["messages"] if m["role"] == "user"]
        self.server.requests.append(users)
        self.send_response(200)
        self.send_header("Content-Type", "text/event-stream")
        self.end_headers()
        try:
            self.wfile.write(b'data: {"choices":[{"index":0,"delta":{"content":"Fixture answer"} }]}\n\n')
            self.wfile.flush()
            self.server.releases[users[-1]].wait(45)
            self.wfile.write(b'data: {"choices":[{"index":0,"delta":{},"finish_reason":"stop"}]}\n\ndata: [DONE]\n\n')
            self.wfile.flush()
        except (BrokenPipeError, ConnectionResetError):
            pass


def wait_for(predicate, message, seconds=15):
    deadline = time.monotonic() + seconds
    while time.monotonic() < deadline:
        if predicate():
            return
        time.sleep(.1)
    raise AssertionError(message)


def check(binary, output):
    output.mkdir(parents=True, exist_ok=True)
    with (tempfile.TemporaryDirectory(prefix="qt-reload-") as tmp,
          private_display(60) as (display, d),
          ThreadingHTTPServer(("127.0.0.1", 0), Provider) as server):
        server.requests = []
        server.releases = {name: threading.Event() for name in ("alpha request", "beta request", "beta draft")}
        threading.Thread(target=server.serve_forever, daemon=True).start()
        root = Path(tmp)
        home, project = root / "home", root / "project-first"
        home.mkdir()
        project.mkdir()
        (home / "models.json").write_text(json.dumps({"providers": {"openrouter": {
            "apiKey": "fixture", "baseUrl": f"http://127.0.0.1:{server.server_port}"}}}))
        (home / "settings.json").write_text(json.dumps({
            "defaultProvider": "openrouter", "defaultModel": "test/model",
            "retry": {"enabled": False}, "memory": {"enabled": False}}))
        extension = root / "presentation.rhai"
        # A real synchronous host call holds the old generation inside its
        # message_update handler. The helper never accesses user files.
        helper = root / "hold.py"
        helper.write_text(
            "from pathlib import Path\nimport time\n"
            "Path('entered').touch()\n"
            "end=time.monotonic()+40\n"
            "while not Path('release').exists() and time.monotonic()<end: time.sleep(.05)\n"
            "if not Path('release').exists(): raise SystemExit(1)\n"
            "Path('returned').touch()\n")
        extension.write_text("""
            fn activate() {
                ctx::ui::setWorkingMessage(#{message: "Old progress"});
                on("message_update", "update");
            }
            fn update(e) {
                if e.assistantMessageEvent.type == "text_delta" {
                    pi::exec(#{command: PYTHON, args: [HELPER], timeout: 45000});
                    try { ctx::ui::setWorkingMessage(#{message: "Stale progress"}); } catch (err) {}
                    try { ctx::ui::setEditorText(#{text: "Stale draft"}); } catch (err) {}
                }
            }
        """.replace("PYTHON", json.dumps(sys.executable)).replace("HELPER", json.dumps(str(helper))))
        env = dict(HOME=tmp, PATH=os.environ["PATH"], DISPLAY=display,
                   QT_CODING_AGENT_DIR=str(home), XDG_RUNTIME_DIR=tmp, WGPU_BACKEND="vulkan")
        try:
            with child([binary, "--cwd", project, "--extension", extension], env=env, cwd=project) as app:
                ui = Desktop(d, window(display, app))
                X.XResizeWindow(d, ui.win, 1320, 990)
                X.XFlush(d)
                time.sleep(2)

                def shot(name):
                    path = output / (name + ".png")
                    sp.run(["import", "-display", display, "-window", hex(ui.win), path], check=True)
                    return sp.check_output(["tesseract", path, "stdout"], text=True,
                                           stderr=sp.DEVNULL)

                def click(x, y):
                    ui.click(x, y)
                    time.sleep(.5)

                def type_text(s):
                    for c in s:
                        ui.key({"/": "slash", " ": "space", "-": "minus"}.get(c, c))
                        time.sleep(.04)

                def submit(s):
                    click(1100, 870)
                    ui.key("a", "Control_L")
                    type_text(s)
                    time.sleep(.4)
                    ui.key("Return")
                    time.sleep(.7)

                click(1036, 105)
                submit("alpha request")
                wait_for(lambda: (project / "entered").exists(),
                         "Old message_update did not enter the held host call")
                before = shot("a-held")
                assert "Old progress" in before, before
                ui.key("n", "Control_L")
                time.sleep(2)
                click(1036, 105)
                extension.write_text("""
                    fn activate() {
                        ctx::ui::setWorkingMessage(#{message: "Replacement progress"});
                        on("message_update", "update");
                    }
                    fn update(e) {
                        if e.assistantMessageEvent.type == "text_delta" {
                            ctx::ui::setWorkingMessage(#{message: "Replacement callback"});
                        }
                    }
                """)
                submit("/reload")
                reloaded = shot("b-reloaded")
                assert "runtime resources reloaded" in reloaded.lower(), reloaded
                submit("beta request")
                wait_for(lambda: len(server.requests) >= 2, "B request not received")
                time.sleep(1)
                active = shot("b-before-old-release")
                assert "Replacement callback" in active, active
                # Write a draft in B while A's extension call is still held.
                click(1100, 870)
                ui.key("a", "Control_L")
                type_text("beta draft")
                time.sleep(.5)
                shot("b-before-release")
                assert not (project / "returned").exists(), "A returned before B had a draft"
                (project / "release").touch()
                wait_for(lambda: (project / "returned").exists(), "Old helper did not return")
                server.releases["alpha request"].set()
                time.sleep(2)
                after = shot("b-after-release")
                assert "Replacement callback" in after and "Stale progress" not in after and "Stale draft" not in after, after
                ui.key("Left", "Alt_L")
                time.sleep(2)
                original = shot("a-after-release")
                assert "stale draft" not in original.lower(), original
                assert "alpha request" in original.lower() and "fixture answer" in original.lower(), original
                ui.key("Right", "Alt_L")
                time.sleep(2)
                click(1100, 870)
                ui.key("a", "Control_L")
                assert copy(ui, display) == "beta draft", after
                ui.key("End")
                server.releases["beta request"].set()
                time.sleep(2)
                # The next turn must use the replacement extension.
                ui.key("Return")
                wait_for(lambda: len(server.requests) >= 3, "B next request not received")
                time.sleep(1)
                active = shot("b-replacement")
                assert "Replacement callback" in active, active
                assert server.requests == [["alpha request"], ["beta request"], ["beta request", "beta draft"]], server.requests
                server.releases["beta draft"].set()
                time.sleep(2)
                shot("b-finished")
                (output / "observations.json").write_text(json.dumps({
                    "binary_sha256": fingerprint(binary), "requests": len(server.requests),
                    "old_callback_entered_and_returned": True,
                    "a_response_observed": True, "b_draft_preserved": True, "replacement_callback_observed": True,
                }, indent=2) + "\n")
        finally:
            (project / "release").touch()
            for release in server.releases.values():
                release.set()
            server.shutdown()
    print("PASS concurrent extension reload and draft isolation")


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("binary", type=Path)
    p.add_argument("output", type=Path)
    args = p.parse_args()
    check(args.binary.resolve(strict=True), args.output.resolve())
