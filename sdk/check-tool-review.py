"""Verify cross-thread mutation review on a private Xvfb desktop."""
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
        self.send_header("Content-Type", "application/json")
        self.end_headers()
        data = {"total_credits": 50, "total_usage": 1} if self.path == "/credits" else [{"id": "test/model", "context_length": 32000}]
        self.wfile.write(json.dumps({"data": data}).encode())

    def do_POST(self):
        request = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        self.server.calls.append(request)
        messages = request["messages"]
        user = next((str(m["content"]) for m in reversed(messages) if m["role"] == "user"), "")
        self.send_response(200)
        self.send_header("Content-Type", "text/event-stream")
        self.end_headers()

        def send(delta, reason=None):
            body = {"choices": [{"index": 0, "delta": delta, "finish_reason": reason}]}
            self.wfile.write(("data: " + json.dumps(body) + "\n\n").encode())
            self.wfile.flush()

        send({"role": "assistant"})
        if messages[-1]["role"] != "tool" and ("Edit A" in user or "Edit B" in user):
            name = "A" if "Edit A" in user else "B"
            args = {"path": name + ".rs", "edits": [{"oldText": "old" + name, "newText": "NEW" + name}]}
            tool = "edit"
            if getattr(self.server, "rollback_patch", None):
                tool = "apply_patch"
                args = {"patch": self.server.rollback_patch}
            send({"tool_calls": [{"index": 0, "type": "function", "id": "edit-" + name,
                                  "function": {"name": tool, "arguments": json.dumps(args)}}]})
            send({}, "tool_calls")
        else:
            send({"content": "Review complete."})
            send({}, "stop")
        self.wfile.write(b"data: [DONE]\n\n")


def check(binary, output, baseline, interrupt):
    output.mkdir(parents=True, exist_ok=True)
    with (tempfile.TemporaryDirectory() as tmp, private_display(60) as (display, d),
          ThreadingHTTPServer(("127.0.0.1", 0), Provider) as server):
        server.calls = []
        threading.Thread(target=server.serve_forever, daemon=True).start()
        root = Path(tmp)
        project, home = root / "project-first", root / "qt"
        project.mkdir()
        home.mkdir()
        for name in "AB":
            (project / (name + ".rs")).write_text("before\nold" + name + "\nafter\n")
        original = {name: (project / (name + ".rs")).read_bytes() for name in "AB"}
        (home / "models.json").write_text(json.dumps({"providers": {
            "openrouter": {"apiKey": "fixture", "baseUrl": f"http://127.0.0.1:{server.server_port}"}
        }}))
        (home / "settings.json").write_text(json.dumps({
            "defaultProvider": "openrouter", "defaultModel": "test/model", "retry": {"enabled": False}
        }))
        env = dict(HOME=tmp, PATH=os.environ["PATH"], DISPLAY=display, QT_CODING_AGENT_DIR=str(home),
                   XDG_RUNTIME_DIR=tmp, WGPU_BACKEND="vulkan")
        with child([binary, "--cwd", project, "--no-extensions", "--queue-mutations", "--model", "openrouter/test/model"],
                   env=env, cwd=project) as app:
            ui = Desktop(d, window(display, app))
            X.XResizeWindow(d, ui.win, 1320, 990)
            X.XFlush(d)
            time.sleep(1)

            def shot(name):
                time.sleep(.55)
                path = output / (name + ".png")
                subprocess.run(["import", "-display", display, "-window", hex(ui.win), path], check=True)
                return path

            def read_labels(path):
                return subprocess.check_output(["tesseract", path, "stdout"], stderr=subprocess.DEVNULL, text=True)

            counter = 0

            def locate(label, occurrence=0):
                nonlocal counter
                counter += 1
                path = shot(f"locate-{counter:02}")
                tsv = subprocess.check_output(["tesseract", path, "stdout", "tsv"], stderr=subprocess.DEVNULL, text=True)
                words = [w for w in csv.DictReader(io.StringIO(tsv), delimiter="\t")
                         if any(c.isalnum() for c in w["text"])]
                wanted = label.lower().split()
                matches = []
                if label == "New thread":
                    for word in words:
                        if "".join(c for c in word["text"].lower() if c.isalnum()) == "newthread":
                            return (int(word["left"]) + int(word["width"]) // 2,
                                    int(word["top"]) + int(word["height"]) // 2)
                for i in range(len(words) - len(wanted) + 1):
                    if [w["text"].lower().strip(".,…") for w in words[i:i+len(wanted)]] == wanted:
                        w = words[i]
                        matches.append((int(w["left"]) + int(w["width"]) // 2,
                                        int(w["top"]) + int(w["height"]) // 2))
                if len(matches) <= occurrence:
                    raise AssertionError(f"Missing {label} [{occurrence}] in {path}")
                return matches[occurrence]

            def click(label, occurrence=0):
                ui.click(*locate(label, occurrence))
                time.sleep(.4)

            def type_text(text):
                for ch in text:
                    if ch.isupper():
                        ui.key(ch.lower(), "Shift_L")
                    else:
                        ui.key({" ": "space", ".": "period", "/": "slash"}.get(ch, ch))
                    time.sleep(.025)

            def submit(text):
                ui.click(1100, 850)
                type_text(text)
                ui.key("Return")
                time.sleep(1.5)

            def wait_calls(n):
                for _ in range(100):
                    if len(server.calls) >= n:
                        return
                    time.sleep(.2)
                raise AssertionError(f"Expected {n} provider calls, got {len(server.calls)}")

            ui.click(1036, 105)
            time.sleep(.5)
            submit("Edit A")
            wait_calls(2)
            ui.click(170, 66)
            time.sleep(.6)
            click("New thread")
            time.sleep(1)
            ui.click(1036, 105)
            time.sleep(.6)
            submit("Edit B")
            wait_calls(4)
            for name in "AB":
                assert (project / (name + ".rs")).read_bytes() == original[name]
            shot("both-pending")
            if not baseline:
                ui.click(1196, 148)
                time.sleep(.5)
                ui.click(1100, 200)
                time.sleep(.8)
                click("Tools")
                shot("pending-approvals")
                click("Disable all")
                time.sleep(.8)
                assert "0 of 22 tools enabled" in read_labels(shot("disabled-tools"))
                assert all((project / (name + ".rs")).read_bytes() == original[name] for name in "AB")
                click("Enable all")
                time.sleep(.8)
                assert "22 of 22 tools enabled" in read_labels(shot("enabled-tools"))
                assert all((project / (name + ".rs")).read_bytes() == original[name] for name in "AB")
                # Review the other thread's request using the shared pending list.
                click("Review", 0)
                assert "A.rs" in read_labels(shot("review-a"))
                click("Approve")
                for _ in range(50):
                    if b"NEWA" in (project / "A.rs").read_bytes():
                        break
                    time.sleep(.2)
                assert (project / "A.rs").read_bytes() == original["A"].replace(b"oldA", b"NEWA")
                assert (project / "B.rs").read_bytes() == original["B"]
                click("Undo")
                for _ in range(50):
                    if (project / "A.rs").read_bytes() == original["A"]:
                        break
                    time.sleep(.2)
                assert (project / "A.rs").read_bytes() == original["A"]
                ui.click(1036, 105)
                time.sleep(.6)
                ui.click(1196, 148)
                time.sleep(.5)
                ui.click(1100, 200)
                time.sleep(.8)
                click("Tools")
                click("Review", 0)
                assert "B.rs" in read_labels(shot("review-b"))
                click("Reject")
                time.sleep(1)
                assert all((project / (name + ".rs")).read_bytes() == original[name] for name in "AB")
                shot("rejected")
            if interrupt:
                ui.click(1036, 105)
                time.sleep(.6)
                submit("Edit A")
                wait_calls(6)
                assert all((project / (name + ".rs")).read_bytes() == original[name] for name in "AB")
                shot("before-interruption")
            (output / "calls.json").write_text(json.dumps(server.calls, indent=2))
        if interrupt:
            with child([binary, "--cwd", project, "--no-extensions", "--queue-mutations",
                        "--model", "openrouter/test/model"], env=env, cwd=project) as restarted:
                ui = Desktop(d, window(display, restarted))
                X.XResizeWindow(d, ui.win, 1320, 990)
                X.XFlush(d)
                time.sleep(2)
                ui.click(195, 975)
                labels = read_labels(shot("interrupted-activity"))
                assert "Interrupted review" in labels, labels
                assert all((project / (name + ".rs")).read_bytes() == original[name] for name in "AB")
        server.shutdown()
    print(f"Verified {'baseline queue' if baseline else 'cross-thread review'} on {fingerprint(binary)}")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--baseline", action="store_true")
    parser.add_argument("--interrupt", action="store_true")
    args = parser.parse_args()
    check(args.binary.resolve(strict=True), args.output.resolve(), args.baseline, args.interrupt)
