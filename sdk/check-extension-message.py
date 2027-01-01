"""Check custom extension messages on a private Xvfb desktop, without a model call."""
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
        self.wfile.write(b'{"data":[]}')

    def do_POST(self):
        self.server.requests.append(self.path)
        self.send_error(500, "No model requests expected")


def check(binary, output):
    output.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="qt-message-") as tmp, \
            private_display(60) as (display, d), \
            ThreadingHTTPServer(("127.0.0.1", 0), Provider) as server:
        server.requests = []
        threading.Thread(target=server.serve_forever, daemon=True).start()
        root = Path(tmp)
        home, project, sessions = (root / n for n in ("home", "project-first", "sessions"))
        for path in (home, project, sessions):
            path.mkdir()
        (home / "models.json").write_text(json.dumps({"providers": {"openrouter": {
            "apiKey": "fixture", "baseUrl": f"http://127.0.0.1:{server.server_port}"}}}))
        (home / "settings.json").write_text(json.dumps({
            "defaultProvider": "openrouter", "defaultModel": "test/model"}))
        extension = root / "messages.rhai"
        extension.write_text("""
            fn activate() {
                registerMessageRenderer("note", "render_note");
                registerMessageRenderer("broken", "render_broken");
                registerShortcut("f7", "seed_note", "Seed rendered note");
                registerShortcut("f8", "seed_broken", "Seed failing note");
                registerShortcut("f9", "seed_plain", "Seed plain note");
                registerShortcut("f10", "seed_hidden", "Seed hidden note");
            }
            fn seed_note(e) {
                pi::sendMessage(#{customType: "note", content: "Original note body",
                    display: true, details: #{level: "warning"}});
            }
            fn seed_broken(e) {
                pi::sendMessage(#{customType: "broken", content: "Fallback broken body", display: true});
            }
            fn seed_plain(e) {
                pi::sendMessage(#{customType: "unregistered", content: "Plain fallback body", display: true});
            }
            fn seed_hidden(e) {
                pi::sendMessage(#{customType: "note", content: "Hidden sentinel body", display: false});
            }
            fn render_note(e) {
                if e.expanded { return #{lines: ["Expanded note details", e.details.level]}; }
                #{lines: ["Rendered note: " + e.content]}
            }
            fn render_broken(e) { throw "fixture renderer failure"; }
        """)
        env = dict(HOME=tmp, PATH=os.environ["PATH"], DISPLAY=display,
                   QT_CODING_AGENT_DIR=str(home), XDG_RUNTIME_DIR=tmp, WGPU_BACKEND="vulkan")
        session = sessions / "fixture.jsonl"
        rows = [
            {"type": "session", "version": 3, "id": "fixture", "cwd": str(project),
             "timestamp": "2026-01-01T00:00:00Z"},
            {"type": "message", "id": "u", "parentId": None,
             "message": {"role": "user", "content": "Fixture question"}},
            {"type": "message", "id": "a", "parentId": "u",
             "message": {"role": "assistant", "content": [{"type": "text", "text": "Fixture answer"}],
                         "provider": "fixture", "model": "test", "usage": {}, "stopReason": "stop"}},
        ]
        session.write_text("".join(json.dumps(row) + "\n" for row in rows))
        args = [binary, "--cwd", project, "--extension", extension, "--session-dir", sessions,
                "--session", session]

        def capture(ui, name):
            time.sleep(.9)
            path = output / (name + ".png")
            subprocess.run(["import", "-display", display, "-window", hex(ui.win), path], check=True)
            return path, subprocess.check_output(["tesseract", path, "stdout"], text=True,
                                                 stderr=subprocess.DEVNULL)

        def button(ui, label):
            path, _ = capture(ui, "locate-" + label.lower().replace(" ", "-"))
            tsv = subprocess.check_output(["tesseract", path, "stdout", "tsv"], text=True,
                                          stderr=subprocess.DEVNULL)
            rows = [r for r in csv.DictReader(io.StringIO(tsv), delimiter="\t")
                    if any(c.isalnum() for c in r["text"]) and int(r["left"]) > 920]
            words = label.lower().split()
            for i in range(len(rows) - len(words) + 1):
                if [r["text"].lower().strip(".,…") for r in rows[i:i+len(words)]] == words:
                    r = rows[i]
                    ui.click(int(r["left"]) + int(r["width"]) // 2,
                             int(r["top"]) + int(r["height"]) // 2)
                    return
            raise AssertionError(f"Missing {label}: {path}")

        def desktop(app):
            ui = Desktop(d, window(display, app))
            X.XResizeWindow(d, ui.win, 1320, 990)
            X.XFlush(d)
            time.sleep(2)
            ui.click(1036, 105)
            return ui

        with child(args, env=env, cwd=project) as app:
            ui = desktop(app)
            ui.key("F7")
            _, text = capture(ui, "rendered")
            assert "Rendered note" in text and "Original note body" in text, text
            button(ui, "Show details")
            _, text = capture(ui, "expanded")
            assert "Expanded note details" in text and "warning" in text, text
            button(ui, "Show less")
            _, text = capture(ui, "collapsed")
            assert "Rendered note" in text and "Expanded note details" not in text, text
            ui.key("F8")
            _, text = capture(ui, "error-fallback")
            assert "Fallback broken body" in text, text
            ui.key("F9")
            _, text = capture(ui, "plain-fallback")
            assert "plain fallback body" in text.lower(), text
            ui.key("F10")
            _, text = capture(ui, "hidden")
            assert "Hidden sentinel body" not in text, text
            assert not server.requests, server.requests
        saved = session.read_text()
        assert all(s in saved for s in ("Original note body", "Fallback broken body",
                                        "Plain fallback body", "Hidden sentinel body")), saved
        with child(args, env=env, cwd=project) as app:
            ui = desktop(app)
            _, text = capture(ui, "reopened")
            assert all(s in text.lower() for s in ("rendered note", "fallback broken body", "plain fallback body")), text
            assert "Hidden sentinel body" not in text, text
            button(ui, "Show details")
            _, text = capture(ui, "reopened-expanded")
            assert "Expanded note details" in text, text
            assert not server.requests, server.requests
        server.shutdown()
        (output / "result.json").write_text(json.dumps({
            "binary_sha256": fingerprint(binary), "provider_posts": len(server.requests),
            "custom_render": True, "expanded": True, "collapsed": True,
            "fallback": True, "hidden_suppressed": True, "reopened": True}, indent=2))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("output", type=Path)
    args = parser.parse_args()
    check(args.binary.resolve(strict=True), args.output.resolve())
