#!/usr/bin/env python3
"""Loopback-only RPC retry and queue checks. Pass the qt-cli binary as argv[1]."""
import json
import os
from pathlib import Path
import queue
import subprocess
import sys
import tempfile
import threading
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

binary = str(Path(sys.argv[1] if len(sys.argv) > 1 else "target/redesign/qt-cli").resolve())
entered = threading.Event()
release = threading.Event()
lock = threading.Lock()
requests = []
fail_first = False


def user_text(body):
    return next((m.get("content", "") for m in reversed(body.get("messages", []))
                 if m.get("role") == "user"), "")


class Provider(BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def do_GET(self):
        self.reply(200, b'{"models":[{"name":"m"}]}', "application/json")

    def reply(self, status, data, content_type):
        self.send_response(status)
        self.send_header("Content-Type", content_type)
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        try:
            self.wfile.write(data)
        except (BrokenPipeError, ConnectionResetError):
            pass

    def do_POST(self):
        global fail_first
        body = json.loads(self.rfile.read(int(self.headers.get("Content-Length", 0))) or b"{}")
        if "chat/completions" not in self.path:
            self.reply(200, b'{"capabilities":["completion","tools","thinking"],"model_info":{"x.context_length":32768}}', "application/json")
            return
        text = user_text(body)
        with lock:
            requests.append(body)
            fail = fail_first
            fail_first = False
        if fail:
            self.reply(503, b'{"error":{"message":"server overloaded, try again"}}', "application/json")
            return
        if text == "hold":
            entered.set()
            if not release.wait(15):
                self.reply(500, b'{}', "application/json")
                return
        chunks = [
            {"choices": [{"delta": {"content": "echo: " + str(text)}}]},
            {"choices": [{"delta": {}, "finish_reason": "stop"}],
             "usage": {"prompt_tokens": 12, "completion_tokens": 3, "total_tokens": 15}},
        ]
        data = "".join("data: " + json.dumps(c) + "\n\n" for c in chunks) + "data: [DONE]\n\n"
        self.reply(200, data.encode(), "text/event-stream")


class Rpc:
    def __init__(self, root, port):
        home = root / "agent"
        work = root / "work"
        user = root / "user"
        for d in (home, work, user):
            d.mkdir()
        (home / "settings.json").write_text(json.dumps({
            "ollama": {"instances": [{"id": "mock", "baseUrl": f"http://127.0.0.1:{port}"}]},
            "defaultProvider": "ollama:mock", "defaultModel": "m",
            "retry": {"enabled": True, "maxRetries": 2, "baseDelayMs": 10000,
                      "provider": {"maxRetries": 0}},
            "compaction": {"enabled": False}, "memory": {"enabled": False},
        }))
        env = {"PATH": os.environ.get("PATH", "/usr/bin:/bin"), "HOME": str(user),
               "QT_CODING_AGENT_DIR": str(home)}
        self.proc = subprocess.Popen([binary, "--mode", "rpc", "--no-session", "--no-tools",
                                      "--no-extensions", "--no-skills", "--no-context-files"],
                                     cwd=work, env=env, stdin=subprocess.PIPE,
                                     stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True)
        self.q = queue.Queue()
        self.seen = []
        self.n = 0
        def read():
            for line in self.proc.stdout:
                self.q.put(json.loads(line))
            self.q.put(None)
        threading.Thread(target=read, daemon=True).start()

    def send(self, kind, **kw):
        self.n += 1
        ident = str(self.n)
        self.proc.stdin.write(json.dumps(dict(id=ident, type=kind, **kw)) + "\n")
        self.proc.stdin.flush()
        return ident

    def wait(self, predicate, start=0, timeout=20):
        for line in self.seen[start:]:
            if predicate(line):
                return line
        deadline = time.monotonic() + timeout
        while time.monotonic() < deadline:
            try:
                line = self.q.get(timeout=max(.01, deadline - time.monotonic()))
            except queue.Empty:
                break
            if line is None:
                raise RuntimeError("CLI exited: " + self.proc.stderr.read())
            self.seen.append(line)
            if predicate(line):
                return line
        raise AssertionError(f"Timeout; recent events: {self.seen[-8:]}")

    def call(self, kind, **kw):
        ident = self.send(kind, **kw)
        result = self.wait(lambda x: x.get("type") == "response" and x.get("id") == ident)
        assert result["success"], result
        return result.get("data")

    def event(self, kind, start=0):
        return self.wait(lambda x: x.get("type") == kind, start)

    def close(self):
        self.proc.stdin.close()
        try:
            self.proc.wait(timeout=10)
        except subprocess.TimeoutExpired:
            self.proc.kill()
            self.proc.wait()
        assert self.proc.returncode == 0, self.proc.stderr.read()


def retry_check(root, port):
    global fail_first
    with lock:
        requests.clear()
        fail_first = True
    rpc = Rpc(root, port)
    try:
        rpc.call("prompt", message="retry")
        start = rpc.event("auto_retry_start")
        assert start["attempt"] == 1, start
        began = time.monotonic()
        rpc.call("abort_retry")
        end = rpc.event("auto_retry_end")
        rpc.event("agent_end")
        assert end["success"] is False, end
        assert time.monotonic() - began < 5, "abort did not interrupt backoff"
        with lock:
            assert len(requests) == 1, requests
        print("PASS active abort_retry: one POST, cancelled backoff, failed retry end, agent end")
    finally:
        rpc.close()


def queue_check(root, port, mode):
    with lock:
        requests.clear()
    entered.clear()
    release.clear()
    rpc = Rpc(root, port)
    try:
        rpc.call("set_steering_mode", mode=mode)
        rpc.call("set_follow_up_mode", mode=mode)
        rpc.call("prompt", message="hold")
        assert entered.wait(10), "provider never entered"
        for kind, message in [("steer", "steer A"), ("steer", "steer B"),
                              ("follow_up", "follow A"), ("follow_up", "follow B")]:
            rpc.call(kind, message=message)
        state = rpc.call("get_state")
        assert state["isStreaming"] and state["pendingMessageCount"] == 4, state
        release.set()
        rpc.event("agent_end")
        with lock:
            observed = [user_text(r) for r in requests]
            # Queues may be delivered together as separate user messages in one request.
            batches = [[m["content"] for m in r["messages"] if m.get("role") == "user"]
                       for r in requests]
        flat = batches[-1]
        assert flat == ["hold", "steer A", "steer B", "follow A", "follow B"], (observed, batches)
        expected = (
            [flat[:n] for n in range(1, 6)]
            if mode == "one-at-a-time" else [flat[:1], flat[:3], flat]
        )
        assert batches == expected, batches
        print(f"PASS {mode}: {len(batches)} POSTs, user order {flat}")
    finally:
        release.set()
        rpc.close()


if __name__ == "__main__":
    server = ThreadingHTTPServer(("127.0.0.1", 0), Provider)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    try:
        with tempfile.TemporaryDirectory(prefix="qt-rpc-queue-") as temp:
            base = Path(temp)
            for name in ("retry", "one-at-a-time", "all"):
                (base / name).mkdir()
            retry_check(base / "retry", server.server_port)
            for mode in ("one-at-a-time", "all"):
                queue_check(base / mode, server.server_port, mode)
    finally:
        release.set()
        server.shutdown()
