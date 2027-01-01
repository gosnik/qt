#!/usr/bin/env python3
"""Offline RPC edge probes. All model traffic is confined to a loopback fixture."""
import json
import os
import pathlib
import queue
import subprocess
import tempfile
import threading
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

CLI = pathlib.Path("target/redesign/qt-cli").resolve()


class Fixture(ThreadingHTTPServer):
    daemon_threads = True

    def __init__(self, count):
        super().__init__(("127.0.0.1", 0), Handler)
        self.count = count
        self.mode = "ok"
        self.entered = threading.Event()
        self.release = threading.Event()
        self.requests = []
        threading.Thread(target=self.serve_forever, daemon=True).start()


class Handler(BaseHTTPRequestHandler):
    def log_message(self, *_):
        pass

    def reply(self, data, status=200, content_type="application/json"):
        body = data.encode()
        self.send_response(status)
        self.send_header("Content-Type", content_type)
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        try:
            self.wfile.write(body)
        except (BrokenPipeError, ConnectionResetError):
            pass

    def do_GET(self):
        if self.path == "/api/tags":
            self.reply(json.dumps({"models": [{"name": "m"}] * self.server.count}))
        else:
            self.reply('{"models":[],"data":[]}')

    def do_POST(self):
        body = json.loads(self.rfile.read(int(self.headers.get("Content-Length", 0))))
        if self.path == "/api/show":
            self.reply('{"capabilities":["completion","thinking"],"model_info":{"x.context_length":32768}}')
            return
        self.server.requests.append((self.path, body))
        mode = self.server.mode
        if mode == "hold":
            self.server.entered.set()
            self.server.release.wait(15)
        if mode == "fail":
            self.reply('{"error":"fixture failure"}', 400)
            return
        if self.path.endswith("/api/chat"):
            self.reply(json.dumps({"model": "m", "message": {"role": "assistant", "content": "Fixture response"}, "done": True, "prompt_eval_count": 10, "eval_count": 3}) + "\n", content_type="application/x-ndjson")
        else:
            chunks = [{"choices": [{"delta": {"role": "assistant", "content": "Fixture response"}}]}, {"choices": [{"delta": {}, "finish_reason": "stop"}]}]
            self.reply("".join("data: " + json.dumps(c) + "\n\n" for c in chunks) + "data: [DONE]\n\n", content_type="text/event-stream")


class Rpc:
    def __init__(self, root, server=None, session=None, persistent=False):
        root.mkdir(exist_ok=True)
        home = root / "agent"
        home.mkdir(exist_ok=True)
        settings = {"memory": {"enabled": False}, "retry": {"enabled": False, "provider": {"maxRetries": 0}}, "compaction": {"enabled": False, "keepRecentTokens": 1}}
        if server:
            settings.update(ollama={"instances": [{"id": "mock", "baseUrl": f"http://127.0.0.1:{server.server_port}", "models": [{"name": "m", "capabilities": ["completion", "thinking"], "contextWindow": 32768}]}]}, defaultProvider="ollama:mock", defaultModel="m")
        (home / "settings.json").write_text(json.dumps(settings))
        env = {k: v for k, v in os.environ.items() if k not in ("PI_CODING_AGENT_SESSION_DIR", "QT_SUBAGENT_CHILD", "QT_SUBAGENT_DEPTH") and not k.startswith(("QT_LOG_", "OPENAI_", "ANTHROPIC_", "OPENROUTER_"))}
        env.update(HOME=str(root), QT_CODING_AGENT_DIR=str(home), PI_OFFLINE="1", NO_PROXY="127.0.0.1,localhost", no_proxy="127.0.0.1,localhost")
        session_args = ["--session-dir", str(root / "sessions")] if persistent else ["--no-session"]
        if session:
            session_args += ["--session", str(session)]
        self.proc = subprocess.Popen([str(CLI), "--mode", "rpc", *session_args, "--offline", "--no-extensions", "--no-tools", "--no-memory"], cwd=root, env=env, stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True, bufsize=1)
        self.lines = queue.Queue()
        self.seen = []
        self.n = 0
        def read():
            for line in self.proc.stdout:
                self.lines.put(json.loads(line))
            self.lines.put(None)
        threading.Thread(target=read, daemon=True).start()

    def send(self, kind, **fields):
        self.n += 1
        ident = str(self.n)
        self.proc.stdin.write(json.dumps({"id": ident, "type": kind, **fields}) + "\n")
        self.proc.stdin.flush()
        return ident

    def wait(self, predicate):
        deadline = time.monotonic() + 25
        while True:
            item = self.lines.get(timeout=max(0.01, deadline - time.monotonic()))
            if item is None:
                raise RuntimeError("RPC exited: " + self.proc.stderr.read())
            self.seen.append(item)
            if predicate(item):
                return item

    def response(self, ident):
        return self.wait(lambda x: x.get("type") == "response" and x.get("id") == ident)

    def call(self, kind, **fields):
        return self.response(self.send(kind, **fields))

    def event(self, kind):
        return self.wait(lambda x: x.get("type") == kind)

    def close(self):
        self.proc.stdin.close()
        try:
            self.proc.wait(timeout=20)
        finally:
            if self.proc.poll() is None:
                self.proc.kill()
        assert self.proc.returncode == 0, self.proc.stderr.read()


def main():
    with tempfile.TemporaryDirectory(prefix="qt-rpc-edges-") as tmp:
        root = pathlib.Path(tmp)
        for count in (0, 1):
            server = Fixture(count) if count else None
            rpc = Rpc(root / f"models-{count}", server)
            try:
                models = rpc.call("get_available_models")
                cycle = rpc.call("cycle_model")
                thinking = rpc.call("cycle_thinking_level")
                print("models", count, json.dumps(models.get("data")), "cycle", json.dumps(cycle), "thinking", json.dumps(thinking))
                assert models["success"] and len(models["data"]["models"]) == count, models
                assert cycle["success"] and cycle.get("data") is None, cycle
                if not count:
                    assert thinking["success"] and thinking.get("data") is None, thinking
                else:
                    assert thinking["success"] and thinking["data"]["level"] == "minimal", thinking
                    assert rpc.call("get_state")["data"]["model"]["id"] == "m"
            finally:
                rpc.close()
                if server:
                    server.shutdown()
        server = Fixture(1)
        rpc = Rpc(root / "compaction", server, persistent=True)
        try:
            clone = rpc.call("clone")
            print("clone empty", json.dumps(clone))
            assert not clone["success"] and "no current entry" in clone["error"], clone
            empty = rpc.call("compact")
            print("empty compact", json.dumps(empty))
            assert not empty["success"], empty
            for prompt in ("first", "second", "third"):
                response = rpc.call("prompt", message=prompt)
                assert response["success"], response
                rpc.event("agent_end")
            before = rpc.call("get_messages")["data"]
            server.mode = "fail"
            start = len(rpc.seen)
            failed = rpc.call("compact")
            print("failed compact", json.dumps(failed), "events", [x for x in rpc.seen[start:] if x.get("type", "").startswith("compaction_")])
            assert not failed["success"] and "fixture failure" in failed["error"], failed
            assert any(x.get("type") == "compaction_end" and not x["aborted"] for x in rpc.seen[start:])
            assert rpc.call("get_messages")["data"] == before
            server.mode = "hold"
            server.entered.clear()
            server.release.clear()
            start = len(rpc.seen)
            ident = rpc.send("compact")
            assert server.entered.wait(15), "no compact request"
            abort = rpc.send("abort")
            # Abort and compact responses can arrive in either order.
            responses = {}
            while len(responses) < 2:
                item = rpc.wait(lambda x: x.get("type") == "response" and x.get("id") in (ident, abort))
                responses[item["id"]] = item
            server.release.set()
            print("cancel compact", json.dumps(responses), "events", [x for x in rpc.seen[start:] if x.get("type", "").startswith("compaction_")])
            assert responses[abort]["success"] and not responses[ident]["success"], responses
            state = rpc.call("get_state")
            assert state["success"] and not state["data"]["isCompacting"], state
            assert any(x.get("type") == "compaction_end" and x["aborted"] for x in rpc.seen[start:])
            assert rpc.call("get_messages")["data"] == before
            server.mode = "ok"
            recovered = rpc.call("compact")
            assert recovered["success"] and recovered["data"]["summary"], recovered
            state = rpc.call("get_state")["data"]
            session_path = pathlib.Path(state["sessionFile"])
            session_id = state["sessionId"]
            assert session_path.is_file() and session_path.is_relative_to(root), session_path
            entries = [json.loads(line) for line in session_path.read_text().splitlines()]
            assert any(e.get("type") == "compaction" and e.get("summary") == recovered["data"]["summary"] for e in entries), entries
            messages = rpc.call("get_messages")["data"]
            print("compact after cancellation", "success; persisted compaction entry")
        finally:
            server.release.set()
            rpc.close()
            server.shutdown()
        server = Fixture(1)
        restored = Rpc(root / "compaction", server, session=session_path, persistent=True)
        try:
            state = restored.call("get_state")["data"]
            assert state["sessionId"] == session_id and state["sessionFile"] == str(session_path), state
            assert restored.call("get_messages")["data"] == messages
            print("restart restored session ID, file and messages after compaction")
        finally:
            restored.close()
            server.shutdown()


if __name__ == "__main__":
    main()
