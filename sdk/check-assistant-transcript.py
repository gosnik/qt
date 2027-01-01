"""Check a streamed desktop turn and its reopened session on isolated Linux X11."""
import argparse
import json
import os
from pathlib import Path
import subprocess
import tempfile
import threading
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

from qt_xvfb import Desktop, X, XT, child, fingerprint, private_display, window


class Fixture(BaseHTTPRequestHandler):
    def do_GET(self):
        if self.path == "/models":
            value = {"data": [{"id": "test/model", "context_length": 32000,
                               "supported_parameters": ["tools"]}]}
        elif self.path == "/credits":
            value = {"data": {"total_credits": 50, "total_usage": 7.25}}
        else:
            self.send_error(404)
            return
        self.send_response(200)
        self.send_header("Content-Type", "application/json")
        self.end_headers()
        self.wfile.write(json.dumps(value).encode())

    def do_POST(self):
        request = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        if self.path != "/chat/completions" or request["model"] != "test/model":
            self.send_error(400)
            return
        turn = len(self.server.calls)
        self.server.calls.append(request)
        self.send_response(200)
        self.send_header("Content-Type", "text/event-stream")
        self.end_headers()

        def send(delta, reason=None):
            data = {"choices": [{"index": 0, "delta": delta, "finish_reason": reason}]}
            self.wfile.write(("data: " + json.dumps(data) + "\n\n").encode())
            self.wfile.flush()

        def tools(*items):
            send({"tool_calls": [
                {"index": i, "type": "function", "id": call,
                 "function": {"name": name, "arguments": json.dumps(args)}}
                for i, (call, name, args) in enumerate(items)
            ]})

        send({"role": "assistant"})
        if turn == 0:
            send({"content": "## Pier notes\n\n- Check **the lantern**\n- Find `Chart.md`\n"})
            self.server.started.set()
            if not self.server.resume.wait(15):
                return
            tools(("a", "read", {"path": "Chapter.md"}), ("b", "read", {"path": "Chart.md"}))
        elif turn == 1:
            tools(("c", "bash", {"command": 'printf "checking lamps\\n"; sleep 4; echo "ready"'}))
            self.server.running.set()
        elif turn == 2:
            tools(("d", "edit", {"path": "Chapter.md", "edits": [
                {"oldText": "The lighthouse.", "newText": "The lantern glowed."}
            ]}))
        else:
            send({"content": "**Inspection complete**\n\n1. Lamp ready\n2. Chart missing\n"})
            time.sleep(0.45)
            send({"content": "\n```rust\nlet signal = 3;\n```"})
        send({}, "tool_calls" if turn < 3 else "stop")
        self.wfile.write(b"data: [DONE]\n\n")
        if turn == 3:
            self.server.finished.set()


def check(binary, output, cancel, scale, compose, develop_wide):
    output.mkdir(exist_ok=True, parents=True)
    with (tempfile.TemporaryDirectory() as folder, private_display(60, scale=scale) as (display, d),
          ThreadingHTTPServer(("127.0.0.1", 0), Fixture) as server):
        server.calls = []
        server.started = threading.Event()
        server.resume = threading.Event()
        server.running = threading.Event()
        server.finished = threading.Event()
        threading.Thread(target=server.serve_forever, daemon=True).start()
        root = Path(folder)
        home = root / "qt"
        project = root / "project-first"
        home.mkdir()
        project.mkdir()
        chapter = project / "Chapter.md"
        chapter.write_bytes(b"The lighthouse.")
        base = f"http://127.0.0.1:{server.server_port}"
        (home / "models.json").write_text(json.dumps({"providers": {
            "openrouter": {"apiKey": "fixture", "baseUrl": base}
        }}))
        (home / "settings.json").write_text(json.dumps({
            "defaultProvider": "openrouter", "defaultModel": "test/model", "retry": {"enabled": False}
        }))
        env = dict(HOME=folder, PATH=os.environ["PATH"], DISPLAY=display,
                   QT_CODING_AGENT_DIR=str(home), XDG_RUNTIME_DIR=folder, WGPU_BACKEND="vulkan",
                   WINIT_X11_SCALE_FACTOR=str(scale))
        args = [binary, "--cwd", project, "--no-extensions", "--model", "openrouter/test/model"]

        def capture(ui, label):
            time.sleep(0.75)
            subprocess.run(["import", "-display", display, "-window", hex(ui.win),
                            output / f"{label}.png"], check=True)
            width = compose or (540 if develop_wide else 380)
            return ui.pixels((1320 - width + 10) * scale, 180 * scale, (width - 25) * scale, 635 * scale)

        def open_chat(app, reopen=False):
            ui = Desktop(d, window(display, app, scale=scale))
            X.XResizeWindow(d, ui.win, 1320 * scale, 990 * scale)
            X.XFlush(d)
            time.sleep(1)
            def click(x, y):
                ui.click(x * scale, y * scale)
                time.sleep(.35)
            def widen():
                if develop_wide and not reopen:
                    subprocess.run(["import", "-display", display, "-window", hex(ui.win),
                                    output / "before-splitter.png"], check=True)
                def move(x):
                    XT.XTestFakeMotionEvent(d, -1, int(x * scale), 450 * scale, 0)
                    X.XFlush(d)
                    time.sleep(.08)
                start = 928 if develop_wide else 1013
                move(start)
                XT.XTestFakeButtonEvent(d, 1, 1, 0)
                X.XFlush(d)
                time.sleep(.22)
                width = compose or 540
                for n in range(1, 9):
                    move(start + (1320 - width - start) * n / 8)
                XT.XTestFakeButtonEvent(d, 1, 0, 0)
                X.XFlush(d)
                move(650)
            if develop_wide and reopen:
                click(1320 - 540 + 108, 105)
            elif compose and reopen:
                click(1320 - compose + 108, 105)
            elif compose:
                click(59, 215)
                click(1263, 22)
                click(1235, 117)
                click(1119, 105)
                widen()
            else:
                click(1036, 105)
                if develop_wide:
                    widen()
            return ui

        with child([*args, "Lighthouse"], env=env, cwd=root) as app:
            ui = open_chat(app)
            assert server.started.wait(10)
            start = capture(ui, "streaming")
            server.resume.set()
            assert server.running.wait(10)
            time.sleep(0.8)
            live = capture(ui, "running")
            if cancel:
                ui.click((1320 - (compose or (540 if develop_wide else 380)) + 255) * scale, 149 * scale)  # Stop the active shell command.
                time.sleep(1)
            else:
                assert server.finished.wait(15)
            final = capture(ui, "complete")
            assert len({start, live, final}) == 3
            expected = b"The lighthouse." if cancel else b"The lantern glowed."
            assert chapter.read_bytes() == expected
            session, = (home / "sessions").rglob("*.jsonl")
            messages = [json.loads(line).get("message", {}) for line in session.read_text().splitlines()]
            results = [m for m in messages if m.get("role") == "toolResult"]
            if cancel:
                assert [r["toolCallId"] for r in results] == list("abc")
                assert results[-1]["details"]["cancelled"] is True
            else:
                assert [r["toolCallId"] for r in results] == list("abcd")
                assert [r.get("isError", False) for r in results] == [False, True, False, False]
                diff = results[-1]["details"]["diff"]
                assert "-The lighthouse." in diff and "+The lantern glowed." in diff
        with child([*args, "--session", session], env=env, cwd=root) as app:
            ui = open_chat(app, reopen=True)
            assert capture(ui, "reopened") == final, "Transcript pixels changed after reopen"
            assert len(server.calls) == (2 if cancel else 4) and chapter.read_bytes() == expected
        server.shutdown()
        print(f"{fingerprint(binary)} verified {len(results)} results and reopened transcript")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--cancel", action="store_true", help="Stop during shell progress and verify cancellation after restart")
    parser.add_argument("--scale", type=int, choices=(1, 2), default=1)
    parser.add_argument("--compose", type=int, choices=(380, 540), help="Compose layout and target Companion width in logical pixels")
    parser.add_argument("--develop-wide", action="store_true", help="Develop layout with a 540-point assistant dock")
    args = parser.parse_args()
    if args.develop_wide and args.compose:
        parser.error("--develop-wide and --compose are mutually exclusive")
    check(args.binary.resolve(strict=True), args.output.resolve(), args.cancel, args.scale, args.compose, args.develop_wide)
