"""Exercise image generation and edit payloads with a loopback provider on Xvfb."""
import argparse
import base64
import csv
from email import policy
from email.parser import BytesParser
import io
import json
import os
from pathlib import Path
import runpy
import subprocess
import sys
import struct
import zlib
import tempfile
import threading
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

from qt_xvfb import Desktop, X, XT, child, fingerprint, private_display, window

media = runpy.run_path(str(Path(__file__).with_name("check-transcript-media.py")))
png, clipboard_png = media["png"], media["clipboard_png"]


class Provider(BaseHTTPRequestHandler):
    def log_message(self, *_args):
        pass

    def do_GET(self):
        assert self.path == "/v1/models", self.path
        self.reply({"data": [{"id": "image-test", "architecture": {
            "input_modalities": ["text", "image"], "output_modalities": ["image"]}},
            {"id": "vision-test", "architecture": {"input_modalities": ["text", "image"], "output_modalities": ["text"]}}]})

    def do_POST(self):
        body = self.rfile.read(int(self.headers["Content-Length"]))
        with self.server.lock:
            self.server.requests.append((self.path, self.headers.get("Content-Type", ""), body))
        if self.path == "/v1/chat/completions":
            data = b'data: {"choices":[{"index":0,"delta":{"role":"assistant","content":"Seen"}}]}\n\ndata: {"choices":[{"index":0,"delta":{},"finish_reason":"stop"}]}\n\ndata: [DONE]\n\n'
            self.send_response(200)
            self.send_header("Content-Type", "text/event-stream")
            self.send_header("Content-Length", str(len(data)))
            self.end_headers()
            self.wfile.write(data)
        else:
            self.reply({"data": [{"b64_json": base64.b64encode(png()).decode()}]})

    def reply(self, value):
        data = json.dumps(value).encode()
        self.send_response(200)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)


def check(binary, out):
    out.mkdir(parents=True, exist_ok=True)
    with (tempfile.TemporaryDirectory() as tmp, private_display(60) as (display, d),
          ThreadingHTTPServer(("127.0.0.1", 0), Provider) as server):
        server.requests, server.lock = [], threading.Lock()
        threading.Thread(target=server.serve_forever, daemon=True).start()
        root = Path(tmp)
        home, project, sessions = (root / name for name in ("agent", "project-first", "sessions"))
        for path in (home, project, sessions):
            path.mkdir()
        base = f"http://127.0.0.1:{server.server_port}"
        architecture = {"input_modalities": ["text", "image"], "output_modalities": ["image"]}
        (home / "settings.json").write_text(json.dumps({
            "defaultProvider": "openai-compatible:box", "defaultModel": "image-test", "retry": {"enabled": False},
            "ollama": {"instances": [{"id": "box", "kind": "openai-compatible", "baseUrl": base,
                "enabled": True, "models": [{"name": "image-test", "details": {"architecture": architecture}},
                    {"name": "vision-test", "details": {"architecture": {"input_modalities": ["text", "image"], "output_modalities": ["text"]}}}]}]}}))
        session = sessions / "images.jsonl"
        session.write_text(json.dumps({"type": "session", "version": 3, "id": "provider-images",
                                       "timestamp": "2026-01-01T00:00:00Z", "cwd": str(project)}) + "\n")
        second = project / "second image.png"
        def chunk(tag, data):
            return struct.pack(">I", len(data)) + tag + data + struct.pack(">I", zlib.crc32(tag + data))
        alternate = (b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", 64, 32, 8, 2, 0, 0, 0))
                     + chunk(b"IDAT", zlib.compress((b"\0" + b"\xaa\x55\x11" * 64) * 32)) + chunk(b"IEND", b""))
        second.write_bytes(alternate)
        env = dict(HOME=tmp, PATH=os.environ["PATH"], DISPLAY=display, QT_CODING_AGENT_DIR=str(home),
                   XDG_RUNTIME_DIR=tmp, WGPU_BACKEND="vulkan", WINIT_X11_SCALE_FACTOR="1")
        args = [binary, "--cwd", project, "--session-dir", sessions, "--session", session,
                "--model", "openai-compatible:box/image-test"]

        def shot(ui, name):
            time.sleep(.8)
            path = out / (name + ".png")
            subprocess.run(["import", "-display", display, "-window", hex(ui.win), str(path)], check=True)
            return path

        def locate(ui, label):
            path = shot(ui, "locator")
            data = subprocess.check_output(["tesseract", path, "stdout", "tsv"], stderr=subprocess.DEVNULL, text=True)
            words = list(csv.DictReader(io.StringIO(data), delimiter="\t"))
            want = label.lower().split()
            for i in range(len(words) - len(want) + 1):
                part = words[i:i + len(want)]
                if [w["text"].lower().strip(".,") for w in part] == want:
                    w = part[0]
                    return int(w["left"]) + int(w["width"]) // 2, int(w["top"]) + int(w["height"]) // 2
            raise AssertionError(f"Cannot locate {label}; see {path}")

        def type_text(ui, text):
            for char in text:
                ui.key({" ": "space", ".": "period", "-": "minus"}.get(char, char))
                time.sleep(.015)

        def wait_request(count):
            for _ in range(200):
                with server.lock:
                    if len(server.requests) >= count:
                        return server.requests[count - 1]
                time.sleep(.1)
            raise AssertionError(f"No request {count}; got {len(server.requests)}")

        def launch():
            return child(args, env=env, cwd=project)

        def paste(ui, value):
            owner = subprocess.Popen([sys.executable, "-c", "import sys,tkinter as t;r=t.Tk();r.withdraw();r.clipboard_clear();r.clipboard_append(sys.argv[1]);r.update();r.after(15000,r.destroy);r.mainloop()", value], env=env)
            try:
                time.sleep(.5)
                ctrl = X.XKeysymToKeycode(d, X.XStringToKeysym(b"Control_L"))
                key = X.XKeysymToKeycode(d, X.XStringToKeysym(b"v"))
                XT.XTestFakeKeyEvent(d, ctrl, 1, 0)
                X.XFlush(d)
                time.sleep(.15)
                XT.XTestFakeKeyEvent(d, key, 1, 0)
                XT.XTestFakeKeyEvent(d, key, 0, 0)
                X.XFlush(d)
                time.sleep(.15)
                XT.XTestFakeKeyEvent(d, ctrl, 0, 0)
                X.XFlush(d)
                time.sleep(1)
            finally:
                owner.terminate()
                owner.wait()

        with launch() as app:
            ui = Desktop(d, window(display, app))
            X.XResizeWindow(d, ui.win, 1320, 990)
            X.XFlush(d)
            time.sleep(1)
            ui.click(1036, 105)
            ui.click(1040, 850)
            type_text(ui, "paint blue water")
            ui.key("Return")
            path, content_type, body = wait_request(1)
            assert path == "/v1/images/generations", (path, body)
            request = json.loads(body)
            assert request["model"] == "image-test" and request["prompt"] == "paint blue water", request
            shot(ui, "live")
            ui.click(*locate(ui, "Copy image"))
            assert clipboard_png(display).startswith(b"\x89PNG\r\n\x1a\n")
            x, y = locate(ui, "Save image")
            ui.click(x + 75, y - 27)
            type_text(ui, "generated.png")
            ui.click(*locate(ui, "Save image"))
            for _ in range(50):
                if (project / "generated.png").exists():
                    break
                time.sleep(.1)
            assert (project / "generated.png").read_bytes() == png()
        with launch() as app:
            ui = Desktop(d, window(display, app))
            X.XResizeWindow(d, ui.win, 1320, 990)
            X.XFlush(d)
            time.sleep(1)
            ui.click(1036, 105)
            shot(ui, "reopened")
            ui.click(1040, 850)
            type_text(ui, "edit the blue water")
            ui.click(*locate(ui, "Attach image"))
            shot(ui, "attached")
            ui.click(1040, 850)
            ui.key("End")
            paste(ui, f'"{second}"')
            shot(ui, "pasted")
            ui.key("Return")
            path, content_type, body = wait_request(2)
            assert path == "/v1/images/edits", (path, body)
            message = BytesParser(policy=policy.default).parsebytes(("Content-Type: " + content_type + "\r\nMIME-Version: 1.0\r\n\r\n").encode() + body)
            parts = [(p.get_param("name", header="content-disposition"), p.get_payload(decode=True)) for p in message.iter_parts()]
            fields = {name: data.decode() for name, data in parts if name != "image[]"}
            images = [data for name, data in parts if name == "image[]"]
            assert fields.get("model") == "image-test" and fields.get("prompt") == "edit the blue water", fields
            assert images == [png(), alternate], (len(images), [len(data) for data in images])
            (out / "requests.json").write_text(json.dumps({"generation": request, "edit": fields, "image_sizes": [len(p) for p in images]}, indent=2))
        # A separate vision conversation checks that arbitrary mixed text and a
        # missing path stay literal, while a valid file URL becomes an image.
        vision_session = sessions / "vision.jsonl"
        vision_session.write_text(json.dumps({"type": "session", "version": 3, "id": "provider-vision",
            "timestamp": "2026-01-01T00:00:00Z", "cwd": str(project)}) + "\n")
        vision_args = [binary, "--cwd", project, "--session-dir", sessions, "--session", vision_session,
                       "--model", "openai-compatible:box/vision-test"]
        with child(vision_args, env=env, cwd=project) as app:
            ui = Desktop(d, window(display, app))
            X.XResizeWindow(d, ui.win, 1320, 990)
            X.XFlush(d)
            time.sleep(1)
            ui.click(1036, 105)
            ui.click(1040, 850)
            mixed = "context " + str(second)
            missing = str(project / "missing.png")
            paste(ui, mixed)
            type_text(ui, " ")
            paste(ui, missing)
            time.sleep(1)
            shot(ui, "literal-fallbacks")
            type_text(ui, " ")
            paste(ui, second.as_uri())
            shot(ui, "file-url-attached")
            ui.key("Return")
            path, _, body = wait_request(3)
            assert path == "/v1/chat/completions", path
            request = json.loads(body)
            user = [m for m in request["messages"] if m["role"] == "user"][-1]
            content = user["content"]
            texts = [c["text"] for c in content if c.get("type") == "text"]
            image_urls = [c["image_url"]["url"] for c in content if c.get("type") == "image_url"]
            assert mixed in "".join(texts) and missing in "".join(texts), texts
            assert len(image_urls) == 1 and base64.b64decode(image_urls[0].split(",", 1)[1]) == alternate, image_urls
            (out / "vision-request.json").write_text(json.dumps({"text": texts, "image_count": len(image_urls)}, indent=2))
        server.shutdown()
    print(f"{fingerprint(binary)} provider image generation/edit verified")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("output", type=Path)
    args = parser.parse_args()
    check(args.binary.resolve(strict=True), args.output.resolve())
