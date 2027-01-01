#!/usr/bin/env python3
"""Verify grouped gateway leases over a streamed response using loopback workers."""

import argparse
import concurrent.futures
import contextlib
import http.client
import json
import os
from pathlib import Path
import socket
import subprocess
import tempfile
import threading
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer


class Worker(BaseHTTPRequestHandler):
    def log_message(self, *_args):
        pass

    def do_GET(self):
        self.send_response(200)
        self.end_headers()
        self.wfile.write(b'{}')

    def do_POST(self):
        body = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        self.server.posted.set()
        self.send_response(200)
        self.send_header("Content-Type", "text/event-stream" if body.get("stream") else "application/json")
        self.end_headers()
        if body.get("stream"):
            try:
                self.wfile.write(b"data: first\n\n")
                self.wfile.flush()
                self.server.finish.wait(20)
                self.wfile.write(b"data: [DONE]\n\n")
                self.wfile.flush()
            except (BrokenPipeError, ConnectionResetError):
                pass
        else:
            self.wfile.write(b'{"ok":true}')


@contextlib.contextmanager
def worker():
    server = ThreadingHTTPServer(("127.0.0.1", 0), Worker)
    server.posted = threading.Event()
    server.finish = threading.Event()
    thread = threading.Thread(target=server.serve_forever, daemon=True)
    thread.start()
    try:
        yield server
    finally:
        server.finish.set()
        server.shutdown()
        server.server_close()
        thread.join(timeout=5)


def free_port():
    with socket.socket() as sock:
        sock.bind(("127.0.0.1", 0))
        return sock.getsockname()[1]


def request(port, model, stream=False):
    conn = http.client.HTTPConnection("127.0.0.1", port, timeout=12)
    try:
        conn.request("POST", "/v1/chat/completions", json.dumps({
            "model": model, "stream": stream,
            "messages": [{"role": "user", "content": "test"}],
        }), {"Content-Type": "application/json"})
        return conn, conn.getresponse()
    except BaseException:
        conn.close()
        raise


def wait_ready(proc, port):
    deadline = time.monotonic() + 20
    while time.monotonic() < deadline:
        if proc.poll() is not None:
            raise RuntimeError(f"qt-cli exited with code {proc.returncode}")
        conn = http.client.HTTPConnection("127.0.0.1", port, timeout=1)
        try:
            conn.request("GET", "/health")
            response = conn.getresponse()
            if response.status != 200:
                raise RuntimeError(f"health returned {response.status}")
            response.read()
            return
        except OSError:
            time.sleep(0.1)
        finally:
            conn.close()
    raise TimeoutError("qt-cli did not start")


def check_case(port, a, b, mode):
    a.posted.clear()
    b.posted.clear()
    a.finish.clear()
    conn, response = request(port, "a", True)
    with concurrent.futures.ThreadPoolExecutor(max_workers=1) as pool:
        try:
            assert response.status == 200, response.status
            first = b"data: first\n\n"
            assert response.read(len(first)) == first
            assert a.posted.is_set()

            def second():
                other, reply = request(port, "b")
                try:
                    return reply.status, reply.read()
                finally:
                    reply.close()
                    other.close()

            pending = pool.submit(second)
            assert not b.posted.wait(0.5), "B reached its worker while A was streaming"
            assert not pending.done(), "B completed while A was streaming"
            if mode == "eof":
                a.finish.set()
                assert b"[DONE]" in response.read()
            else:
                if conn.sock is not None:
                    conn.sock.shutdown(socket.SHUT_RDWR)
                response.close()
                conn.close()
            status, body = pending.result(timeout=8)
            assert status == 200 and json.loads(body) == {"ok": True}, (status, body)
            assert b.posted.is_set()
            print(f"PASS {mode}: B blocked during A stream and completed after release", flush=True)
        finally:
            a.finish.set()
            response.close()
            conn.close()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("cli", type=Path, help="path to qt-cli")
    binary = parser.parse_args().cli.resolve(strict=True)
    with tempfile.TemporaryDirectory(prefix="qt-stream-lease-") as tmp, worker() as a, worker() as b:
        root = Path(tmp)
        home = root / "agent"
        home.mkdir()
        workers = [
            {"id": name, "kind": "attach", "baseUrl": f"http://127.0.0.1:{server.server_port}",
             "models": [name]}
            for name, server in (("a", a), ("b", b))
        ]
        (home / "settings.json").write_text(json.dumps({"localModels": {"workers": workers}}))
        env = {"HOME": tmp, "PATH": os.environ["PATH"], "QT_CODING_AGENT_DIR": str(home),
               "PI_OFFLINE": "1"}
        port = free_port()
        with (root / "server.log").open("w+") as log:
            proc = subprocess.Popen([
                str(binary), "serve", "--host", "127.0.0.1", "--port", str(port),
                "--no-agent", "--no-memory", "--no-extensions",
            ], cwd=root, env=env, stdout=log, stderr=log)
            try:
                wait_ready(proc, port)
                for mode in ("eof", "drop"):
                    check_case(port, a, b, mode)
            except BaseException:
                log.flush()
                log.seek(0)
                print("qt-cli log:", log.read()[-3000:], flush=True)
                raise
            finally:
                a.finish.set()
                proc.terminate()
                try:
                    proc.wait(timeout=5)
                except subprocess.TimeoutExpired:
                    proc.kill()
                    proc.wait()


if __name__ == "__main__":
    main()
