"""Verify working presentation with a paused loopback stream on private Xvfb."""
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

from qt_xvfb import Desktop, X, private_display, child, window


class Provider(BaseHTTPRequestHandler):
    def do_GET(self):
        self.send_response(200)
        self.end_headers()
        self.wfile.write(b'{"data":[]}')

    def do_POST(self):
        payload = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        self.server.requests.append(payload)
        self.send_response(200)
        self.send_header("Content-Type", "text/event-stream")
        self.end_headers()
        self.wfile.write(b'data: {"choices":[{"index":0,"delta":{"reasoning_content":"PRIVATE_THOUGHT_SENTINEL"}}]}\n\n')
        self.wfile.flush()
        self.server.started.set()
        self.server.release.wait(60)
        self.wfile.write(b'data: {"choices":[{"index":0,"delta":{"content":"Fixture reply"},"finish_reason":"stop"}]}\n\ndata: [DONE]\n\n')
        self.wfile.flush()


def check(binary, output, reduced=False):
    output.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory() as tmp, private_display(60) as (display, d), ThreadingHTTPServer(("127.0.0.1", 0), Provider) as server:
        server.requests = []
        server.started = threading.Event()
        server.release = threading.Event()
        threading.Thread(target=server.serve_forever, daemon=True).start()
        root = Path(tmp)
        home, project = root / "home", root / "project-first"
        home.mkdir()
        project.mkdir()
        (project / "note.md").write_text("Local note.\n")
        (home / "models.json").write_text(json.dumps({"providers": {"openrouter": {"apiKey": "fixture", "baseUrl": f"http://127.0.0.1:{server.server_port}"}}}))
        (home / "settings.json").write_text(json.dumps({"defaultProvider": "openrouter", "defaultModel": "test/model", "hideThinkingBlock": True}))
        extension = root / "working.rhai"
        extension.write_text("""
            fn activate() {
                registerShortcut("f5", "reset_work", "Default progress");
                registerShortcut("f6", "static_work", "Static progress");
                registerShortcut("f7", "plain_work", "Message only");
                registerShortcut("f8", "hide_work", "Hide work indicator");
                registerShortcut("f9", "show_work", "Show work indicator");
                ctx::ui::setWorkingMessage(#{message: "Fixture working"});
                ctx::ui::setWorkingIndicator(#{frames: ["Alpha", "Bravo"], intervalMs: 900});
                ctx::ui::setHiddenThinkingLabel(#{label: "Private fixture thinking"});
            }
            fn reset_work(e) { ctx::ui::setWorkingIndicator(#{}); }
            fn static_work(e) { ctx::ui::setWorkingIndicator(#{frames: ["Steady"]}); }
            fn plain_work(e) { ctx::ui::setWorkingIndicator(#{frames: []}); }
            fn hide_work(e) { ctx::ui::setWorkingVisible(#{visible: false}); }
            fn show_work(e) { ctx::ui::setWorkingVisible(#{visible: true}); }
        """)
        env = dict(HOME=tmp, PATH=os.environ["PATH"], DISPLAY=display, QT_CODING_AGENT_DIR=str(home), XDG_RUNTIME_DIR=tmp, WGPU_BACKEND="vulkan")
        with child([binary, "--cwd", project, "--extension", extension], env=env, cwd=project) as app:
            ui = Desktop(d, window(display, app))

            def capture(name):
                path = output / (name + ".png")
                subprocess.run(["import", "-display", display, "-window", hex(ui.win), path], check=True)
                return subprocess.check_output(["tesseract", path, "stdout"], stderr=subprocess.DEVNULL, text=True)

            def click_label(label):
                path = output / "menu.png"
                subprocess.run(["import", "-display", display, "-window", hex(ui.win), path], check=True)
                data = subprocess.check_output(
                    ["tesseract", path, "stdout", "tsv"], stderr=subprocess.DEVNULL, text=True
                )
                rows = [row for row in csv.DictReader(io.StringIO(data), delimiter="\t") if row["text"].strip()]
                words = label.lower().split()
                for i in range(len(rows) - len(words) + 1):
                    part = rows[i:i + len(words)]
                    if [row["text"].lower() for row in part] == words:
                        x = int(part[0]["left"]) + (int(part[-1]["left"]) + int(part[-1]["width"]) - int(part[0]["left"])) // 2
                        y = int(part[0]["top"]) + int(part[0]["height"]) // 2
                        ui.click(x, y)
                        return
                raise AssertionError(f"Missing menu label {label!r}")

            X.XResizeWindow(d, ui.win, 1320, 990)
            X.XFlush(d)
            time.sleep(2)
            if reduced:
                ui.click(34, 22)  # Workspace menu
                time.sleep(0.6)
                before = ui.pixels(20, 130, 14, 14)
                click_label("Reduce motion")
                ui.key("Escape")
                time.sleep(0.6)
                ui.click(34, 22)
                time.sleep(0.6)
                after = ui.pixels(20, 130, 14, 14)
                subprocess.run(["import", "-display", display, "-window", hex(ui.win),
                                output / "menu-reduced.png"], check=True)
                assert before != after, "Reduce motion checkbox did not change"
                ui.key("Escape")
                time.sleep(0.6)
            ui.click(1036, 105)
            time.sleep(1)
            ui.click(1100, 870)
            for key in "hello":
                ui.key(key)
            ui.key("Return")
            if not server.started.wait(15):
                capture("no-request")
                raise RuntimeError("Provider did not receive a request")
            time.sleep(1)
            if reduced:
                # Capture before OCR to avoid sampling at the animation period.
                start = time.monotonic()
                count = 0
                while time.monotonic() - start < 2.5:
                    ui.key("Shift_L")  # Request an unrelated input repaint.
                    subprocess.run(["import", "-display", display, "-window", hex(ui.win),
                                    output / f"running-{count}.png"], check=True)
                    count += 1
                    time.sleep(0.25)
                for i in range(count):
                    text = subprocess.check_output(
                        ["tesseract", output / f"running-{i}.png", "stdout"],
                        stderr=subprocess.DEVNULL, text=True,
                    )
                    assert "PRIVATE_THOUGHT_SENTINEL" not in text, text
                    assert "Fixture working" in text and "Private fixture thinking" in text, text
                    assert "Alpha" in text and "Bravo" not in text, text
            else:
                seen = set()
                for i in range(12):
                    text = capture(f"running-{i}")
                    assert "PRIVATE_THOUGHT_SENTINEL" not in text, text
                    assert "Fixture working" in text, text
                    assert "Private fixture thinking" in text, text
                    for frame in ("Alpha", "Bravo"):
                        if frame in text:
                            seen.add(frame)
                    if len(seen) == 2:
                        break
                assert len(seen) == 2, seen
            ui.key("F8")
            time.sleep(1)
            text = capture("hidden")
            assert "Fixture working" not in text, text
            assert "Private fixture thinking" in text, text
            ui.key("F9")
            time.sleep(1)
            text = capture("shown")
            assert "Fixture working" in text, text
            for key, label in [("F6", "static"), ("F7", "plain"), ("F5", "default")]:
                ui.key(key)
                time.sleep(.8)
                text = capture(label)
                assert "Fixture working" in text, text
                assert ("Steady" in text) == (key == "F6"), text
                assert "Alpha" not in text and "Bravo" not in text
            # The default spinner occupies the 12-point slot immediately left
            # of the working message. Compare only that slot, avoiding the
            # composer caret and other independently changing UI.
            frames = []
            for i in range(12):
                frames.append(ui.pixels(941, 811, 15, 17))
                time.sleep(0.09)
            if reduced:
                assert len(set(frames)) == 1, "Default indicator moved with Reduce motion enabled"
            else:
                assert len(set(frames)) > 1, "Default indicator did not visibly animate"
            server.release.set()
            time.sleep(3)
            text = capture("finished")
            assert "Fixture reply" in text and "Fixture working" not in text, text
            ui.click(1100, 870)
            for key in "beacon":
                ui.key(key)
            time.sleep(1)
            text = capture("composer")
            assert "beacon" in text, text
            def submit(value):
                ui.click(1100, 870)
                ui.key("a", "Control_L")
                for char in value:
                    ui.key("slash" if char == "/" else char)
                time.sleep(.4)
                ui.key("Return")
                time.sleep(2)

            submit("/new")
            text = capture("new")
            assert "Fixture reply" not in text and "Fixture working" not in text, text
            server.started.clear()
            server.release.clear()
            try:
                submit("second")
                assert server.started.wait(10), "Second conversation did not start"
                text = capture("second")
                assert "Fixture working" in text and "Private fixture thinking" in text, text
                assert "PRIVATE_THOUGHT_SENTINEL" not in text
                assert len(server.requests) == 2
                messages = server.requests[-1]["messages"]
                assert [m["content"] for m in messages if m["role"] == "user"] == ["second"], messages
            finally:
                server.release.set()
            time.sleep(2)
            extension.write_text("""
                fn activate() {
                    ctx::ui::setWorkingMessage(#{message: "Revised progress"});
                }
            """)
            submit("/reload")
            server.started.clear()
            server.release.clear()
            try:
                submit("third")
                assert server.started.wait(10), "Reloaded conversation did not start"
                text = capture("reloaded")
                assert "Revised progress" in text and "Fixture working" not in text, text
                assert "Private fixture thinking" not in text and "PRIVATE_THOUGHT_SENTINEL" not in text, text
                assert len(server.requests) == 3
            finally:
                server.release.set()
            print(f"PASS: indicator modes, default motion (reduced={reduced}), hidden label, visibility, completion, second thread, reload")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--reduced", action="store_true", help="Check with Reduce motion enabled")
    args = parser.parse_args()
    check(args.binary.resolve(), args.output.resolve(), args.reduced)
