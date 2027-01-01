"""Exercise MCP resource cancellation in an isolated Xvfb desktop.

Usage: python3 sdk/check-mcp-cancel.py PATH_TO_QT OUTPUT
The child stdio server deliberately answers cancelled requests late. No network
or user configuration is used. Requires the same tools as check-mcp-index.py.
"""
import argparse
import csv
from contextlib import nullcontext
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import io
import json
import os
import queue
from pathlib import Path
import subprocess
import sys
import tempfile
import threading
import time

from qt_xvfb import Desktop, X, child, fingerprint, private_display, window


def serve(log):
    """Small concurrent-enough JSON-RPC fixture; cancelled replies are adversarial."""
    counts = {}
    # Preserve attempt counts across reconnects so the same fixture can answer
    # a successful read on the replacement process.
    for line in log.read_text().splitlines():
        event = json.loads(line)
        message = event.get("message", {})
        method = message.get("method")
        if method == "resources/read":
            counts["read"] = counts.get("read", 0) + 1
        elif method == "resources/list" and message.get("params", {}).get("cursor"):
            counts["page2"] = counts.get("page2", 0) + 1
    held = {}

    def record(event):
        with log.open("a") as f:
            f.write(json.dumps(event) + "\n")

    def reply(id_, result):
        print(json.dumps({"jsonrpc": "2.0", "id": id_, "result": result}), flush=True)
        record({"event": "reply", "id": id_, "result": result})

    record({"event": "start", "pid": os.getpid()})
    for line in sys.stdin:
        q = json.loads(line)
        method, params = q.get("method"), q.get("params") or {}
        record({"event": "request", "pid": os.getpid(), "message": q})
        if method == "notifications/cancelled":
            id_ = params.get("requestId")
            result = held.pop(id_, None)
            if result is not None:
                reply(id_, result)
            continue
        if "id" not in q:
            continue
        id_ = q["id"]
        if method == "initialize":
            reply(id_, {"protocolVersion": "2025-03-26", "capabilities": {"resources": {}, "tools": {}},
                        "serverInfo": {"name": "cancel-fixture", "version": "1"}})
        elif method == "tools/list":
            reply(id_, {"tools": []})
        elif method == "resources/list":
            cursor = params.get("cursor")
            if not cursor:
                reply(id_, {"resources": [{"uri": "fixture://first", "name": "First"}], "nextCursor": "page2"})
            else:
                counts["page2"] = counts.get("page2", 0) + 1
                if counts["page2"] == 1:
                    held[id_] = {"resources": [{"uri": "fixture://stale", "name": "Stale page"}]}
                    record({"event": "held", "id": id_, "kind": "page"})
                else:
                    reply(id_, {"resources": [{"uri": "fixture://second", "name": "Second"}]})
        elif method == "resources/read":
            uri = params["uri"]
            if log.with_suffix(".exit-read").exists():
                record({"event": "exit-during-read", "id": id_})
                sys.exit(3)
            counts["read"] = counts.get("read", 0) + 1
            if counts["read"] == 1:
                held[id_] = {"contents": [{"uri": uri, "text": "STALE-READ"}]}
                record({"event": "held", "id": id_, "kind": "read"})
            else:
                reply(id_, {"contents": [{"uri": uri, "mimeType": "text/plain", "text": "FRESH-READ"}]})
        else:
            reply(id_, {})


def http_fixture(log):
    """Loopback streamable HTTP with independent POSTs and deliberately late SSE."""
    lock = threading.Lock()
    sessions = {}
    held = {}
    counts = {}

    def record(event):
        with lock, log.open("a") as f:
            f.write(json.dumps(event) + "\n")

    class Handler(BaseHTTPRequestHandler):
        def log_message(self, *_):
            pass

        def respond(self, status, body=b"", content_type="application/json", session=None):
            self.send_response(status)
            self.send_header("Content-Type", content_type)
            self.send_header("Content-Length", str(len(body)))
            if session:
                self.send_header("Mcp-Session-Id", session)
            self.end_headers()
            try:
                self.wfile.write(body)
                self.wfile.flush()
            except (BrokenPipeError, ConnectionResetError):
                pass

        def do_DELETE(self):
            session = self.headers.get("Mcp-Session-Id")
            record({"event": "delete", "session": session})
            self.respond(200)

        def do_POST(self):
            q = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
            method, params = q.get("method"), q.get("params") or {}
            session = self.headers.get("Mcp-Session-Id")
            record({"event": "request", "session": session, "message": q})
            id_ = q.get("id")
            def reply(result, sid=None):
                body = json.dumps({"jsonrpc": "2.0", "id": id_, "result": result}).encode()
                self.respond(200, body, session=sid)
            if method == "initialize":
                with lock:
                    sid = "session-" + str(len(sessions) + 1)
                    sessions[sid] = True
                reply({"protocolVersion": "2025-03-26", "capabilities": {"resources": {}, "tools": {}},
                       "serverInfo": {"name": "cancel-http-fixture", "version": "1"}}, sid)
                return
            if not sessions.get(session):
                self.respond(404, b"unknown session")
                return
            if method == "notifications/cancelled":
                with lock:
                    signal = held.get((session, params.get("requestId")))
                if signal:
                    signal.set()
                self.respond(202)
                return
            if id_ is None:
                self.respond(202)
                return
            if method == "tools/list":
                reply({"tools": []})
                return
            if method == "resources/list" and not params.get("cursor"):
                reply({"resources": [{"uri": "fixture://first", "name": "First"}], "nextCursor": "page2"})
                return
            if method == "resources/read" and log.with_suffix(".exit-read").exists():
                record({"event": "exit-during-read", "id": id_})
                self.respond(404, b"session expired")
                return
            kind = "page" if method == "resources/list" else "read"
            if method not in ("resources/list", "resources/read"):
                reply({})
                return
            with lock:
                counts[kind] = counts.get(kind, 0) + 1
                first = counts[kind] == 1
            if not first:
                reply({"resources": [{"uri": "fixture://second", "name": "Second"}]} if kind == "page"
                      else {"contents": [{"uri": params["uri"], "text": "FRESH-READ"}]})
                return
            result = ({"resources": [{"uri": "fixture://stale", "name": "Stale page"}]} if kind == "page"
                      else {"contents": [{"uri": params["uri"], "text": "STALE-READ"}]})
            signal = threading.Event()
            with lock:
                held[(session, id_)] = signal
            record({"event": "held", "id": id_, "kind": kind})
            # Start an SSE response, then wait for the cancellation POST on a
            # separate connection. A dropped response may no longer be writable.
            self.send_response(200)
            self.send_header("Content-Type", "text/event-stream")
            self.end_headers()
            try:
                self.wfile.write(b": waiting\n\n")
                self.wfile.flush()
                signal.wait(20)
                record({"event": "late-reply", "id": id_, "result": result, "cancelled": signal.is_set()})
                body = json.dumps({"jsonrpc": "2.0", "id": id_, "result": result})
                self.wfile.write(("data: " + body + "\n\n").encode())
                self.wfile.flush()
            except (BrokenPipeError, ConnectionResetError):
                pass
            finally:
                with lock:
                    held.pop((session, id_), None)

    server = ThreadingHTTPServer(("127.0.0.1", 0), Handler)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    return server


def sse_fixture(log):
    """Legacy MCP SSE: one GET stream per session and separate POST endpoint."""
    lock = threading.Lock()
    streams = {}
    held = {}
    counts = {}

    def record(event):
        with lock, log.open("a") as f:
            f.write(json.dumps(event) + "\n")

    class Handler(BaseHTTPRequestHandler):
        def log_message(self, *_):
            pass

        def accepted(self):
            self.send_response(202)
            self.send_header("Content-Length", "0")
            self.end_headers()

        def do_GET(self):
            if self.path != "/sse":
                self.send_error(404)
                return
            with lock:
                sid = str(len(streams) + 1)
                stream = streams[sid] = queue.Queue()
            record({"event": "stream-open", "session": sid})
            self.send_response(200)
            self.send_header("Content-Type", "text/event-stream")
            self.end_headers()
            try:
                self.wfile.write(f"event: endpoint\ndata: /messages?sessionId={sid}\n\n".encode())
                self.wfile.flush()
                while True:
                    try:
                        message = stream.get(timeout=1)
                    except queue.Empty:
                        message = b": keep-alive\n\n"
                    if message is None:
                        break
                    self.wfile.write(message)
                    self.wfile.flush()
            except (BrokenPipeError, ConnectionResetError):
                pass
            finally:
                record({"event": "stream-closed", "session": sid})

        def do_POST(self):
            sid = self.path.partition("sessionId=")[2]
            stream = streams.get(sid)
            if stream is None:
                self.send_error(404)
                return
            q = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
            method, params, id_ = q.get("method"), q.get("params") or {}, q.get("id")
            record({"event": "request", "session": sid, "message": q})
            def send(result, response_id=id_):
                body = json.dumps({"jsonrpc": "2.0", "id": response_id, "result": result})
                stream.put(("data: " + body + "\n\n").encode())
            if method == "notifications/cancelled":
                key = (sid, params.get("requestId"))
                with lock:
                    result = held.pop(key, None)
                if result is not None:
                    record({"event": "late-reply", "id": key[1], "result": result, "cancelled": True})
                    send(result, key[1])
            elif id_ is None:
                pass
            elif method == "initialize":
                send({"protocolVersion": "2024-11-05", "capabilities": {"resources": {}, "tools": {}},
                      "serverInfo": {"name": "cancel-sse-fixture", "version": "1"}})
            elif method == "tools/list":
                send({"tools": []})
            elif method == "resources/list" and not params.get("cursor"):
                send({"resources": [{"uri": "fixture://first", "name": "First"}], "nextCursor": "page2"})
            elif method == "resources/read" and log.with_suffix(".exit-read").exists():
                record({"event": "exit-during-read", "id": id_})
                stream.put(None)
            elif method in ("resources/list", "resources/read"):
                kind = "page" if method == "resources/list" else "read"
                with lock:
                    counts[kind] = counts.get(kind, 0) + 1
                    first = counts[kind] == 1
                if first:
                    result = ({"resources": [{"uri": "fixture://stale", "name": "Stale page"}]} if kind == "page"
                              else {"contents": [{"uri": params["uri"], "text": "STALE-READ"}]})
                    with lock:
                        held[(sid, id_)] = result
                    record({"event": "held", "id": id_, "kind": kind})
                else:
                    send({"resources": [{"uri": "fixture://second", "name": "Second"}]} if kind == "page"
                         else {"contents": [{"uri": params["uri"], "text": "FRESH-READ"}]})
            else:
                send({})
            self.accepted()

    server = ThreadingHTTPServer(("127.0.0.1", 0), Handler)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    return server


def check(binary, output, http=False, sse=False):
    output.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory() as tmp, private_display(60) as (display, d):
        root = Path(tmp)
        home, project = root / "agent", root / "project-first"
        home.mkdir()
        project.mkdir()
        log = root / "server.jsonl"
        log.touch()
        with (sse_fixture(log) if sse else http_fixture(log) if http else nullcontext()) as server:
            _check(binary, output, http, sse, root, display, d, home, project, log, server)


def _check(binary, output, http, sse, root, display, d, home, project, log, server):
        tmp = str(root)
        config = ({"url": f"http://127.0.0.1:{server.server_port}/sse", "transport": "sse"} if sse
                  else {"url": f"http://127.0.0.1:{server.server_port}/mcp", "transport": "streamable-http"} if http
                  else {"command": sys.executable, "args": [str(Path(__file__).resolve()), "--server", str(log)]})
        (project / ".mcp.json").write_text(json.dumps({"mcpServers": {"mock": config}}))
        (home / "models.json").write_text(json.dumps({"providers": {"openrouter": {
            "apiKey": "fixture", "baseUrl": "http://127.0.0.1:9"}}}))
        (home / "settings.json").write_text(json.dumps({"defaultProvider": "openrouter", "defaultModel": "test/model"}))
        env = dict(HOME=tmp, PATH=os.environ["PATH"], DISPLAY=display, QT_CODING_AGENT_DIR=str(home),
                   XDG_RUNTIME_DIR=tmp, WGPU_BACKEND="vulkan", PI_OFFLINE="1")
        with child([binary, "--cwd", project, "--no-extensions", "--model", "openrouter/test/model"],
                   env=env, cwd=project) as app:
            ui = Desktop(d, window(display, app))
            X.XResizeWindow(d, ui.win, 1320, 990)
            X.XFlush(d)
            time.sleep(5)

            def shot(name):
                time.sleep(.8)
                path = output / (name + ".png")
                subprocess.run(["import", "-display", display, "-window", hex(ui.win), path], check=True)
                return subprocess.check_output(["tesseract", path, "stdout"], text=True,
                                               stderr=subprocess.DEVNULL).lower()

            def click(label, last=False):
                deadline = time.monotonic() + 12
                while time.monotonic() < deadline:
                    path = output / "_locate.png"
                    subprocess.run(["import", "-display", display, "-window", hex(ui.win), path], check=True)
                    rows = list(csv.DictReader(io.StringIO(subprocess.check_output(
                        ["tesseract", path, "stdout", "tsv"], text=True, stderr=subprocess.DEVNULL)), delimiter="\t"))
                    words = label.lower().split()
                    matches = [rows[i:i+len(words)] for i in range(len(rows)-len(words)+1)
                               if [r["text"].lower().strip(".,:") for r in rows[i:i+len(words)]] == words]
                    if matches:
                        group = matches[-1 if last else 0]
                        x = (int(group[0]["left"]) + int(group[-1]["left"]) + int(group[-1]["width"])) // 2
                        y = int(group[0]["top"]) + int(group[0]["height"]) // 2
                        ui.click(x, y)
                        time.sleep(.6)
                        return
                    time.sleep(.3)
                raise AssertionError(f"Missing control {label!r}; inspect {path}")

            def events():
                return [json.loads(s) for s in log.read_text().splitlines()]

            def wait_event(pred, description):
                deadline = time.monotonic() + 12
                while time.monotonic() < deadline:
                    match = next((e for e in events() if pred(e)), None)
                    if match:
                        return match
                    time.sleep(.1)
                raise AssertionError(f"Missing {description}: {events()}")

            def held(kind):
                return wait_event(lambda e: e.get("event") == "held" and e.get("kind") == kind, kind)

            def cancelled(id_):
                return wait_event(lambda e: e.get("event") == "request"
                                  and e["message"].get("method") == "notifications/cancelled"
                                  and e["message"]["params"].get("requestId") == id_, f"cancel {id_}")

            ui.click(990, 65)
            time.sleep(.5)
            ui.click(1035, 105)
            time.sleep(.5)
            ui.click(1080, 860)
            ui.key("a", "Control_L")
            for ch in "/mcp":
                ui.key({" /": "slash", "/": "slash"}.get(ch, ch))
            time.sleep(.5)
            ui.click(966, 922)
            time.sleep(2)
            click("Browse resources")
            first = shot("first-page")
            assert "first" in first, first
            click("Next resources page")
            page = held("page")
            assert "cancel request" in shot("page-pending")
            click("Cancel request")
            cancelled(page["id"])
            after = shot("page-cancelled")
            assert "first" in after and "stale" not in after, after
            click("Next resources page")
            second = shot("page-retried")
            assert "first" in second and "second" in second and "stale" not in second, second
            click("first", last=True)
            read = held("read")
            assert "cancel request" in shot("read-pending")
            click("Cancel request")
            cancelled(read["id"])
            assert "stale-read" not in shot("read-cancelled")
            click("first", last=True)
            fresh = shot("read-retried")
            assert "fresh-read" in fresh and "stale-read" not in fresh, fresh
            click("Reconnect")
            time.sleep(1)
            click("Browse resources")
            reconnected = shot("reconnected")
            assert "first" in reconnected, reconnected
            click("first", last=True)
            assert "fresh-read" in shot("reconnected-read")
            exit_flag = log.with_suffix(".exit-read")
            exit_flag.touch()
            click("first", last=True)
            wait_event(lambda e: e.get("event") == "exit-during-read", "server exit during read")
            deadline = time.monotonic() + 25
            while True:
                failed = shot("server-exited")
                if ("stream closed" in failed if sse else "404" in failed if http
                        else "server exited" in failed or "stdio" in failed and "exited" in failed):
                    break
                if time.monotonic() >= deadline:
                    raise AssertionError(f"Server exit was not reported: {failed}")
            exit_flag.unlink()
            click("Reconnect")
            time.sleep(1)
            click("Browse resources")
            assert "first" in shot("reconnected-after-exit")
            click("first", last=True)
            assert "fresh-read" in shot("read-after-exit")
            records = events()
            pages = [e["message"]["params"] for e in records if e.get("event") == "request"
                     and e["message"].get("method") == "resources/list"
                     and e["message"].get("params", {}).get("cursor") == "page2"]
            assert len(pages) == 2, pages
            if sse:
                assert len([e for e in records if e.get("event") == "stream-open"]) >= 2
                assert len([e for e in records if e.get("event") == "late-reply" and e["cancelled"]]) == 2
            elif http:
                assert len([e for e in records if e.get("event") == "request"
                            and e["message"].get("method") == "initialize"]) >= 2
                assert len([e for e in records if e.get("event") == "late-reply" and e["cancelled"]]) == 2
            else:
                assert len([e for e in records if e.get("event") == "start"]) >= 2
            (output / "server.jsonl").write_text(log.read_text())
            (output / "result.json").write_text(json.dumps({"binary_sha256": fingerprint(binary),
                "cancelled_ids": [page["id"], read["id"]], "page2_requests": len(pages),
                "transport": "sse" if sse else "streamable-http" if http else "stdio",
                "reconnected": True, "server_exit_or_expiry_during_read": True}, indent=2) + "\n")
            print(f"Verified resource cancellation and retry; evidence in {output}")


if __name__ == "__main__":
    if len(sys.argv) == 3 and sys.argv[1] == "--server":
        serve(Path(sys.argv[2]))
    else:
        p = argparse.ArgumentParser(description=__doc__)
        p.add_argument("binary", type=Path)
        p.add_argument("output", type=Path)
        transport = p.add_mutually_exclusive_group()
        transport.add_argument("--http", action="store_true", help="Use loopback streamable HTTP instead of stdio")
        transport.add_argument("--sse", action="store_true", help="Use loopback legacy SSE instead of stdio")
        a = p.parse_args()
        check(a.binary.resolve(strict=True), a.output.resolve(), a.http, a.sse)
