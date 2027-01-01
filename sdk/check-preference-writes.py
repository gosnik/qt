#!/usr/bin/env python3
"""Verify scope and thinking controls with a loopback catalog on private Xvfb."""
import argparse
import csv
import ctypes
import fcntl
import io
import json
import os
from pathlib import Path
import subprocess as sp
import struct
import tempfile
import threading
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

from qt_xvfb import Desktop, X, child, fingerprint, private_display, window

MODELS = [
    {"id": "example/adjustable", "context_length": 32000,
     "reasoning": {"mandatory": True, "default_enabled": True, "supported_efforts": ["high", "low", "none"]}},
    {"id": "example/optional", "context_length": 32000,
     "reasoning": {"mandatory": False, "default_enabled": True, "supported_efforts": ["high", "none"]}},
]


class Fixture(BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def do_GET(self):
        if self.path.startswith("/models"):
            data = {"data": MODELS}
        elif self.path.startswith("/credits"):
            data = {"data": {"total_credits": 40, "total_usage": 1}}
        else:
            self.send_error(404)
            return
        self.send_response(200)
        self.end_headers()
        self.wfile.write(json.dumps(data).encode())

    def do_POST(self):
        body = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        self.server.requests.append(body)
        self.send_response(200)
        self.send_header("Content-Type", "text/event-stream")
        self.end_headers()
        event = {"choices": [{"index": 0, "delta": {"content": "Fixture reply"}, "finish_reason": "stop"}]}
        self.wfile.write(("data: " + json.dumps(event) + "\n\ndata: [DONE]\n\n").encode())


def check(binary, out):
    out.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="qt-preferences-") as tmp, private_display(60) as (display, d), \
            ThreadingHTTPServer(("127.0.0.1", 0), Fixture) as server:
        server.requests = []
        threading.Thread(target=server.serve_forever, daemon=True).start()
        root = Path(tmp)
        home, project = root / "home", root / "project-first"
        home.mkdir()
        project.mkdir()
        (home / "models.json").write_text(json.dumps({"providers": {"openrouter": {
            "apiKey": "dummy", "baseUrl": f"http://127.0.0.1:{server.server_port}"}}}))
        settings = home / "settings.json"
        settings.write_text(json.dumps({"defaultProvider": "openrouter", "defaultModel": "example/adjustable",
                                        "enabledModels": ["openrouter/example/adjustable"]}))
        env = dict(HOME=tmp, PATH=os.environ["PATH"], QT_CODING_AGENT_DIR=str(home),
                   DISPLAY=display, XDG_RUNTIME_DIR=tmp, WGPU_BACKEND="vulkan")
        with child([binary, "--cwd", project, "--no-extensions", "--model",
                    "openrouter/example/adjustable", "Inspect"], env=env, cwd=root) as app:
            ui = Desktop(d, window(display, app))
            import ctypes as C
            X.XResizeWindow.argtypes = [C.c_void_p, C.c_ulong, C.c_uint, C.c_uint]
            X.XResizeWindow(d, ui.win, 1320, 990)
            X.XFlush(d)

            def capture(label):
                time.sleep(.8)
                path = out / (label + ".png")
                sp.run(["import", "-display", display, "-window", hex(ui.win), path], check=True)
                data = sp.check_output(["tesseract", path, "stdout", "--psm", "11", "tsv"],
                                       text=True, stderr=sp.DEVNULL)
                return list(csv.DictReader(io.StringIO(data), delimiter="\t"))

            def locate(rows, word, right=True):
                candidates = [r for r in rows if (r["text"].lower().strip(".,:") == word.lower() or r["text"].lower().strip(".,:").endswith("/" + word.lower()))
                              and (not right or int(r["left"]) > 930)]
                assert candidates, (word, [(r["text"], r["left"], r["top"]) for r in rows if int(r["left"]) > 930])
                r = candidates[0]
                return int(r["left"]) + int(r["width"]) // 2, int(r["top"]) + int(r["height"]) // 2

            def slash(command):
                ui.click(1054, 855)
                for key in ("slash", *command):
                    ui.key(key if key != "-" else "minus")
                    time.sleep(.04)
                ui.key("Return")

            deadline = time.monotonic() + 20
            while not server.requests:
                assert time.monotonic() < deadline, "initial loopback request missing"
                time.sleep(.1)
            ui.click(1036, 105)
            time.sleep(.6)
            slash("settings")
            time.sleep(1)
            rows = capture("00-general")
            ui.click(*locate(rows, "General"))
            rows = capture("00-general-open")
            resize = locate(rows, "Resize")
            original_settings = settings.read_text()
            # Settings use atomic rename, so count publications of settings.json.
            libc = ctypes.CDLL(None, use_errno=True)
            watch_fd = libc.inotify_init1(os.O_NONBLOCK | os.O_CLOEXEC)
            assert watch_fd >= 0, "inotify initialization failed"
            assert libc.inotify_add_watch(watch_fd, os.fsencode(home), 0x80) >= 0, "inotify watch failed"
            with (home / "settings.json.lock").open("a+") as lock:
                fcntl.flock(lock.fileno(), fcntl.LOCK_EX)
                try:
                    ui.click(*resize)
                    rows = capture("00-saving")
                    assert any(r["text"].lower().strip("… .") == "saving" for r in rows), "missing Saving state"
                    ui.click(*resize)
                    rows = capture("00-still-saving")
                    assert any(r["text"].lower().strip("… .") == "saving" for r in rows), "UI stopped responding"
                    assert settings.read_text() == original_settings, "write escaped held lock"
                finally:
                    fcntl.flock(lock.fileno(), fcntl.LOCK_UN)
            deadline = time.monotonic() + 10
            while json.loads(settings.read_text()).get("images", {}).get("autoResize") is not False:
                assert time.monotonic() < deadline, "locked preference did not save"
                time.sleep(.1)
            rows = capture("00-saved")
            assert json.loads(settings.read_text())["images"]["autoResize"] is False
            time.sleep(1)
            publications = []
            while True:
                try:
                    data = os.read(watch_fd, 65536)
                except BlockingIOError:
                    break
                offset = 0
                while offset < len(data):
                    _, mask, _, length = struct.unpack_from("iIII", data, offset)
                    name = data[offset + 16:offset + 16 + length].split(b"\0", 1)[0]
                    if mask & 0x80 and name == b"settings.json":
                        publications.append(name)
                    offset += 16 + length
            os.close(watch_fd)
            assert len(publications) == 1, f"expected one settings publication, got {len(publications)}"
            ui.click(1152, 66)
            time.sleep(.5)
            ui.click(1036, 105)
            time.sleep(.5)
            slash("scoped-models")
            time.sleep(1)
            rows = capture("01-scope")
            # Checkbox label OCR may split provider and model into multiple words.
            ui.click(*locate(rows, "adjustable"))
            rows = capture("02-last-model")
            assert json.loads(settings.read_text()).get("enabledModels") == ["openrouter/example/adjustable"], settings.read_text()
            # Enable all is the explicit route to an empty/unrestricted scope.
            ui.click(*locate(rows, "Enable"))
            time.sleep(1)
            rows = capture("03-all")
            assert not json.loads(settings.read_text()).get("enabledModels"), settings.read_text()
            # A valid external scope change must survive a stale UI write.
            external = json.dumps({"defaultProvider": "openrouter", "defaultModel": "example/adjustable",
                                   "enabledModels": ["openrouter/example/adjustable"]})
            settings.write_text(external)
            ui.click(*locate(rows, "optional"))
            rows = capture("04-stale-refused")
            assert settings.read_text() == external
            assert any(r["text"].lower().strip(".") == "elsewhere" for r in rows), "missing stale refusal"
            # A malformed backing file must also survive an attempted write.
            malformed = '{ malformed settings sentinel'
            settings.write_text(malformed)
            ui.click(*locate(rows, "optional"))
            rows = capture("05-malformed-refused")
            assert settings.read_text() == malformed, settings.read_text()
            assert any(r["text"].lower().strip(".") == "parsing" for r in rows), "missing parse refusal"
            # Restore settings before the next action.
            settings.write_text(json.dumps({"defaultProvider": "openrouter", "defaultModel": "example/adjustable"}))
            ui.click(1152, 66)
            time.sleep(.5)
            ui.click(1036, 105)
            time.sleep(.5)
            slash("thinking")
            rows = capture("06-thinking")
            ui.click(*locate(rows, "high"))
            capture("07-thinking-selected")
            ui.click(1152, 66)
            time.sleep(.5)
            ui.click(1036, 105)
            ui.click(1054, 855)
            for key in "confirm":
                ui.key(key)
            ui.key("Return")
            deadline = time.monotonic() + 15
            while len(server.requests) < 2:
                assert time.monotonic() < deadline, "confirmation request missing"
                time.sleep(.1)
            req = server.requests[-1]
            assert req.get("reasoning", {}).get("effort", req.get("reasoning_effort")) == "high", req
        (out / "requests.json").write_text(json.dumps(server.requests, indent=2))
        server.shutdown()
    print(f"PASS preference writes {fingerprint(binary)}")


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("binary", type=Path)
    p.add_argument("output", type=Path)
    a = p.parse_args()
    check(a.binary.resolve(strict=True), a.output.resolve())
