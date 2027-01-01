"""Verify a manual thinking choice as the same streamed reply becomes history."""

import argparse, csv, io, json, os, subprocess, tempfile, threading, time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from qt_xvfb import Desktop, X, XT, child, fingerprint, private_display, window


class Fixture(BaseHTTPRequestHandler):
    def do_GET(self):
        data = (
            [{"id": "test/model", "context_length": 32000}]
            if self.path == "/models"
            else {"total_credits": 40, "total_usage": 1}
        )
        self.send_response(200)
        self.end_headers()
        self.wfile.write(json.dumps({"data": data}).encode())

    def do_POST(self):
        r = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        assert self.path == "/chat/completions" and r["model"] == "test/model"
        self.server.messages = r["messages"]
        self.send_response(200)
        self.send_header("Content-Type", "text/event-stream")
        self.end_headers()

        def send(delta, reason=None):
            body = {"choices": [{"index": 0, "delta": delta, "finish_reason": reason}]}
            self.wfile.write(("data: " + json.dumps(body) + "\n\n").encode())
            self.wfile.flush()

        send({"role": "assistant", "reasoning": "Beacon evidence"})
        self.server.started.set()
        if self.server.resume.wait(30):
            send({"reasoning": " with additional observations"})
            send({"content": "Completed reply"}, "stop")
            self.wfile.write(b"data: [DONE]\n\n")


def check(binary, out, boundary=False):
    out.mkdir(parents=True, exist_ok=True)
    with (
        tempfile.TemporaryDirectory() as tmp,
        private_display(60) as (display, d),
        ThreadingHTTPServer(("127.0.0.1", 0), Fixture) as server,
    ):
        server.started = threading.Event()
        server.resume = threading.Event()
        threading.Thread(target=server.serve_forever, daemon=True).start()
        root = Path(tmp)
        home = root / "qt"
        project = root / "project-first"
        home.mkdir()
        project.mkdir()
        (home / "models.json").write_text(
            json.dumps(
                {
                    "providers": {
                        "openrouter": {
                            "apiKey": "dummy",
                            "baseUrl": f"http://127.0.0.1:{server.server_port}",
                        }
                    }
                }
            )
        )
        env = dict(
            HOME=tmp,
            PATH=os.environ["PATH"],
            QT_CODING_AGENT_DIR=str(home),
            DISPLAY=display,
            XDG_RUNTIME_DIR=tmp,
            WGPU_BACKEND="vulkan",
        )
        extra = ["Inspect"]
        if boundary:
            session = home / "sessions" / "boundary.jsonl"
            session.parent.mkdir()
            rows = [
                dict(
                    type="session",
                    version=3,
                    id="boundary",
                    timestamp="2026-12-29T00:00:00Z",
                    cwd=str(project),
                )
            ]

            def add(role, content, **kwargs):
                i = len(rows)
                rows.append(
                    dict(
                        type="message",
                        id=f"m{i}",
                        parentId=f"m{i - 1}" if i > 1 else None,
                        message=dict(role=role, content=content, **kwargs),
                    )
                )

            add("user", "Retired harbour")
            add("user", "Abandoned sibling")
            add("user", "First")
            rows[-1]["parentId"] = "m1"
            rows.append(dict(type="compaction", id="m4", parentId="m3",
                             firstKeptEntryId="m3", tokensBefore=4096,
                             summary="Beacon summary"))
            add(
                "assistant",
                [
                    dict(
                        type="toolCall",
                        id="b",
                        name="bash",
                        arguments=dict(command="Coast"),
                    )
                ],
                stopReason="toolUse",
            )
            add(
                "toolResult",
                [dict(type="text", text="Result " + "x" * 250)],
                toolCallId="b",
                toolName="bash",
                isError=False,
            )
            add(
                "assistant",
                [dict(type="text", text=f"Anchor {i}") for i in range(46)],
                stopReason="stop",
            )
            session.write_text("".join(json.dumps(r) + "\n" for r in rows))
            extra = ["--session", session]
        with child(
            [
                binary,
                "--cwd",
                project,
                "--no-extensions",
                "--model",
                "openrouter/test/model",
                *extra,
            ],
            env=env,
            cwd=root,
        ) as app:
            ui = Desktop(d, window(display, app))

            def capture(label):
                time.sleep(0.85)
                path = out / (label + ".png")
                subprocess.run(
                    ["import", "-display", display, "-window", hex(ui.win), path],
                    check=True,
                )
                data = subprocess.check_output(
                    ["tesseract", path, "stdout", "tsv"],
                    text=True,
                    stderr=subprocess.DEVNULL,
                )
                return {
                    r["text"].lower(): (
                        int(r["left"]) + int(r["width"]) // 2,
                        int(r["top"]) + int(r["height"]) // 2,
                    )
                    for r in csv.DictReader(io.StringIO(data), delimiter="\t")
                    if int(r["left"]) > 930
                }

            if boundary:
                time.sleep(1)
                ui.click(1036, 105)
                time.sleep(0.7)
                XT.XTestFakeMotionEvent(d, -1, 1150, 350, 0)
                for _ in range(60):
                    for down in (1, 0):
                        XT.XTestFakeButtonEvent(d, 4, down, 0)
                X.XFlush(d)
                before = capture("before")
                ui.click(*before["coast"])
                assert "arguments" in capture("expanded")
                ui.click(*before["coast"])
                time.sleep(0.5)
                ui.click(1060, 750)
                for k in "inspect":
                    ui.key(k)
                ui.key("Return")
                assert server.started.wait(10)
                after = capture("during")
                context = json.dumps(server.messages)
                assert "Beacon summary" in context and "First" in context
                assert "Abandoned sibling" not in context and "Retired harbour" not in context
                for anchor in ("coast", "3"):
                    assert abs(before[anchor][1] - after[anchor][1]) <= 1, (anchor, before[anchor], after[anchor])
                print("Coast y", before["coast"][1], after["coast"][1], "compacted provider context verified")
                ui.click(*after["coast"])
                assert "arguments" not in capture("compact")
                server.resume.set()
                time.sleep(1.2)
                assert (
                    "x" * 250 in session.read_text()
                    and "Completed reply" in session.read_text()
                )
                print(
                    f"{fingerprint(binary)} moving 48-row boundary preserved original result"
                )
                return
            assert server.started.wait(10)
            time.sleep(0.9)
            ui.click(1036, 105)
            words = capture("stream")
            assert "beacon" in words, words
            ui.click(*words["thinking"])
            assert "beacon" not in capture("closed")
            ui.click(1054, 746)
            for key in ("slash", *"thinking", "space"):
                ui.key(key)
                time.sleep(0.04)
            time.sleep(0.5)
            capture("choices")
            ui.key("Escape")
            capture("cancelled")
            server.resume.set()
            words = capture("complete")
            assert "completed" in words and "beacon" not in words, words
            ui.click(*words["thinking"])
            assert "observations" in capture("opened")
            print(
                f"{fingerprint(binary)} preserved manual thinking choice at completion"
            )


if __name__ == "__main__":
    p = argparse.ArgumentParser()
    p.add_argument("binary", type=Path)
    p.add_argument("out", type=Path)
    p.add_argument("--boundary", action="store_true")
    a = p.parse_args()
    check(a.binary.resolve(strict=True), a.out.resolve(), a.boundary)
