#!/usr/bin/env python3
"""Linux-only check of real, exclusive CPU workers. No network beyond loopback."""
import argparse
import http.client
import json
import os
from pathlib import Path
import signal
import socket
import subprocess as sp
import tempfile
import time


def ports():
    with socket.socket() as a, socket.socket() as b, socket.socket() as c:
        for s in (a, b, c):
            s.bind(("127.0.0.1", 0))
        return [s.getsockname()[1] for s in (a, b, c)]


def occupied_worker(gateway, worker):
    """An occupied model port must not receive HTTP or start a second server."""
    with socket.socket() as listener:
        listener.bind(("127.0.0.1", worker))
        listener.listen()
        listener.settimeout(3)
        conn = http.client.HTTPConnection("127.0.0.1", gateway, timeout=10)
        try:
            conn.request("POST", "/v1/chat/completions", json.dumps({
                "model": "first", "messages": [{"role": "user", "content": "Hello"}],
            }), {"Content-Type": "application/json"})
            response = conn.getresponse()
            body = response.read()
            assert response.status == 503 and b"already in use" in body, (response.status, body[:200])
            probe, _ = listener.accept()
            with probe:
                probe.settimeout(2)
                assert probe.recv(1) == b"", "unrelated listener received application data"
        finally:
            conn.close()


def stream(port, name):
    conn = http.client.HTTPConnection("127.0.0.1", port, timeout=90)
    try:
        conn.request("POST", "/v1/chat/completions", json.dumps({
            "model": name, "stream": True, "temperature": 0, "max_tokens": 24,
            "messages": [{"role": "user", "content": "Name the capital city of France."}],
        }), {"Content-Type": "application/json"})
        response = conn.getresponse()
        assert response.status == 200, (response.status, response.read()[:300])
        pieces = []
        for line in response:
            if line.strip() == b"data: [DONE]":
                break
            if line.startswith(b"data: "):
                chunk = json.loads(line[6:])
                for choice in chunk["choices"]:
                    pieces.append(choice["delta"].get("content") or "")
        else:
            raise RuntimeError("stream ended before DONE")
        assert "".join(pieces).strip(), "empty completion"
        return len("".join(pieces))
    finally:
        conn.close()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for arg in ("cli", "server", "first", "second"):
        parser.add_argument(arg, type=lambda name: Path(name).resolve(strict=True))
    args = parser.parse_args()
    assert not args.first.samefile(args.second)
    with tempfile.TemporaryDirectory(prefix="qt-gguf-") as tmp:
        root = Path(tmp)
        agent = root / "agent"
        agent.mkdir()
        env = dict(HOME=tmp, PATH=os.environ["PATH"], QT_CODING_AGENT_DIR=str(agent),
                   PI_OFFLINE="1", HF_HUB_OFFLINE="1")
        launches = root / "launches"
        launcher = root / "launch"
        # A nonblocking lock across exec checks exclusivity before a replacement
        # can load weights. exec preserves the PID observed by the supervisor.
        launcher.write_text("""#!/usr/bin/env python3
import fcntl, os, sys
f = open(os.path.join(os.environ['HOME'], 'launches'), 'a')
fcntl.flock(f, fcntl.LOCK_EX | fcntl.LOCK_NB)
os.set_inheritable(f.fileno(), True)
print(os.getpid(), sys.argv[sys.argv.index('--alias') + 1], file=f, flush=True)
os.execv(sys.argv[1], sys.argv[1:])
""")
        launcher.chmod(0o700)
        port, a, b = ports()
        workers = [{
            "id": name, "kind": "llama-server", "binary": str(launcher),
            "port": worker_port, "readyTimeoutSecs": 60, "group": "test",
            "args": [str(args.server), "-m", str(weights), "-ngl", "0", "-t", "2",
                     "-c", "4096", "-np", "1", "--alias", name + "-upstream"],
            "models": [{"id": name, "upstream": name + "-upstream",
                        "contextWindow": 4096, "maxTokens": 48}],
        } for name, worker_port, weights in (("first", a, args.first), ("second", b, args.second))]
        (agent / "settings.json").write_text(json.dumps({
            "localModels": {"workers": workers}, "retry": {"enabled": False}}))

        def started():
            return [line.split() for line in launches.read_text().splitlines()] if launches.exists() else []

        def alive(pid):
            return Path("/proc", pid).exists()

        def check_stopped():
            for _ in range(50):
                if not any(alive(pid) for pid, _ in started()):
                    return
                time.sleep(.1)
            raise RuntimeError("worker still present after CLI exit")

        try:
            with sp.Popen([args.cli, "serve", "--host", "127.0.0.1", "--port", str(port),
                           "--no-agent", "--no-memory", "--no-extensions"], env=env, cwd=root) as proc:
                try:
                    for _ in range(200):
                        assert proc.poll() is None
                        try:
                            with socket.create_connection(("127.0.0.1", port), timeout=1):
                                break
                        except OSError:
                            time.sleep(.1)
                    occupied_worker(port, a)
                    assert not started(), "managed process ran on a busy port"
                    print("PASS busy model port refused before launch")
                    for index, name in enumerate(("first", "second", "first"), 1):
                        count = stream(port, name)
                        jobs = started()
                        assert len(jobs) == index and jobs[-1][1] == name + "-upstream", jobs
                        assert alive(jobs[-1][0]) and not any(alive(pid) for pid, _ in jobs[:-1])
                        print(f"PASS {name} streamed {count} characters and reached DONE", flush=True)
                finally:
                    proc.send_signal(signal.SIGINT)
                    try:
                        proc.wait(timeout=20)
                    except sp.TimeoutExpired:
                        proc.kill()
                        raise
                assert proc.returncode == 0, proc.returncode
            check_stopped()
            run = sp.run([args.cli, "--no-extensions", "--no-memory", "--no-session",
                          "--no-tools", "--model", "local/second", "--mode", "json",
                          "-p", "Name one city in France."], cwd=root, env=env,
                         capture_output=True, text=True, timeout=90)
            assert run.returncode == 0, run.stderr[-500:]
            events = [json.loads(line) for line in run.stdout.splitlines() if line]
            reply = next(e["message"] for e in events if e.get("type") == "message_end"
                         and e["message"]["role"] == "assistant")
            assert reply["provider"] == "local" and reply["model"] == "second"
            assert any(p.get("text", "").strip() for p in reply["content"]), reply.get("errorMessage")
            assert len(started()) == 4 and started()[-1][1] == "second-upstream"
            check_stopped()
            print("PASS local/second provider and shutdown")
        except BaseException:
            for path in (agent / "local-models").glob("*.log"):
                print(path.name, path.read_text(errors="replace")[-800:])
            raise
        finally:
            for pid, _ in started():
                # Only recover workers from this run that still have this local model open.
                try:
                    proc = Path("/proc", pid)
                    if ((proc / "exe").samefile(args.server)
                            and f"HOME={tmp}".encode() in (proc / "environ").read_bytes().split(b"\0")):
                        os.kill(int(pid), signal.SIGKILL)
                except ProcessLookupError:
                    pass
                except FileNotFoundError:
                    pass


if __name__ == "__main__":
    main()
