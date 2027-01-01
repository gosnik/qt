"""Start each server entry point on a private loopback port with a disposable home."""
import argparse
import http.client
import os
from pathlib import Path
import re
import subprocess
import tempfile
import time


def check(binary, mode, flag, disabled):
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp)
        env = dict(HOME=tmp, PATH=os.environ["PATH"], QT_CODING_AGENT_DIR=str(root / "agent"))
        log = root / "serve.log"
        args = [binary, mode, "--offline", "--no-extensions", "--host", "127.0.0.1",
                "--port", "0", flag, "fixture-only", disabled]
        with log.open("wb") as output, subprocess.Popen(
            args, cwd=tmp, env=env, stdin=subprocess.DEVNULL, stdout=output, stderr=output
        ) as app:
            try:
                deadline = time.monotonic() + 25
                while time.monotonic() < deadline and app.poll() is None:
                    match = re.search(rb"listening on http://127\.0\.0\.1:(\d+)", log.read_bytes())
                    if match:
                        break
                    time.sleep(.1)
                else:
                    raise AssertionError(log.read_text())

                def status(path, **headers):
                    conn = http.client.HTTPConnection("127.0.0.1", int(match[1]), timeout=5)
                    try:
                        conn.request("GET", path, headers=headers)
                        reply = conn.getresponse()
                        reply.read()
                        return reply.status
                    finally:
                        conn.close()

                on, off = "/v1/models", "/usage"
                if disabled == "--no-gateway":
                    on, off = off, on
                assert status("/health") == 200
                assert status(on) == 401
                assert status(on, Authorization="Bearer wrong") == 401
                assert status(on, Authorization="Bearer fixture-only") == 200
                assert status(on, **{"x-api-key": "fixture-only"}) == 200
                assert status(off, Authorization="Bearer fixture-only") == 404
                assert b"fixture-only" not in log.read_bytes()
                print(binary.name, mode, flag, disabled, "passed")
            finally:
                if app.poll() is None:
                    app.terminate()
                    try:
                        app.wait(timeout=10)
                    except subprocess.TimeoutExpired:
                        app.kill()
                        raise


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("cli", type=Path)
    parser.add_argument("desktop", type=Path)
    args = parser.parse_args()
    check(args.cli.resolve(strict=True), "serve", "--api-key", "--no-agent")
    check(args.desktop.resolve(strict=True), "serve", "--server-api-key", "--no-gateway")
    check(args.desktop.resolve(strict=True), "--headless", "--api-key", "--no-gateway")
