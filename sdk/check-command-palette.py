"""Check command palette preparation and Companion navigation on private Xvfb."""
import argparse
import json
import os
from pathlib import Path
import subprocess
import tempfile
import threading
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

from qt_xvfb import Desktop, X, child, fingerprint, private_display, window


class Loopback(BaseHTTPRequestHandler):
    def do_GET(self):
        self.send_response(200)
        self.end_headers()
        self.wfile.write(json.dumps({"data": []}).encode())

    def do_POST(self):
        self.server.posts += 1
        self.send_error(500)


def check(binary, output):
    output.mkdir(parents=True, exist_ok=True)
    with (tempfile.TemporaryDirectory() as tmp, private_display(60) as (display, d),
          ThreadingHTTPServer(("127.0.0.1", 0), Loopback) as server):
        server.posts = 0
        threading.Thread(target=server.serve_forever, daemon=True).start()
        root = Path(tmp)
        home, project = root / "qt", root / "project-first"
        home.mkdir()
        project.mkdir()
        (home / "prompts").mkdir()
        (home / "prompts" / "fixturetemplate.md").write_text("Review this fixture.")
        extension = root / "fixture.rhai"
        extension.write_text('fn activate() { registerCommand("fixturecommand", "Fixture command", "Test command"); }\nfn command_fixturecommand(args) { #{ text: "fixture" } }')
        (home / "models.json").write_text(json.dumps({"providers": {"openrouter": {
            "apiKey": "fixture", "baseUrl": f"http://127.0.0.1:{server.server_port}"}}}))
        (home / "settings.json").write_text(json.dumps({"defaultProvider": "openrouter", "defaultModel": "test/model"}))
        env = dict(HOME=tmp, PATH=os.environ["PATH"], DISPLAY=display, QT_CODING_AGENT_DIR=str(home),
                   XDG_RUNTIME_DIR=tmp, WGPU_BACKEND="vulkan")
        with child([binary, "--cwd", project, "--model", "openrouter/test/model", "--extension", extension],
                   env=env, cwd=project) as app:
            ui = Desktop(d, window(display, app))
            X.XResizeWindow(d, ui.win, 1320, 990)
            X.XFlush(d)
            time.sleep(1)

            def type_text(text):
                for ch in text:
                    ui.key({"/": "slash", " ": "space", "-": "minus"}.get(ch, ch))
                    time.sleep(.02)

            def shot(name):
                time.sleep(.8)
                path = output / (name + ".png")
                subprocess.run(["import", "-display", display, "-window", hex(ui.win), path], check=True)
                return path

            def ocr(path):
                return subprocess.check_output(["tesseract", path, "stdout"], stderr=subprocess.DEVNULL, text=True).lower()

            def search(query):
                ui.key("k", "Control_L")
                time.sleep(.6)
                ui.key("a", "Control_L")
                type_text(query)

            search("companion")
            assert "companion" in ocr(shot("companion"))
            ui.key("Escape")
            search("chat")
            assert "chat" in ocr(shot("chat"))
            ui.key("Return")
            time.sleep(.7)
            for query in ("/thinking", "fixturetemplate", "fixturecommand"):
                search(query)
                assert query.lstrip("/") in ocr(shot(query.lstrip("/"))).replace(" ", "")
                ui.key("Escape")
                time.sleep(.4)
            search("fixturecommand")
            time.sleep(.5)
            ui.key("Return")
            assert "fixturecommand" in ocr(shot("prepared")).replace(" ", "")
            type_text("draft")
            search("/thinking")
            shot("occupied")
            ui.key("Return")
            time.sleep(.5)
            ui.key("Escape")
            assert "fixturecommand" in ocr(shot("preserved")).replace(" ", "")
            assert server.posts == 0, "Palette sent a provider request"
        server.shutdown()
    print(f"Verified {fingerprint(binary)}; evidence in {output}")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("output", type=Path)
    args = parser.parse_args()
    check(args.binary.resolve(strict=True), args.output.resolve())
