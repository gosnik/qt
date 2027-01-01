#!/usr/bin/env python3
"""Verify review continuation and refusal on a private desktop and loopback provider."""
import argparse
import csv
import importlib.util
import io
import json
import os
from pathlib import Path
import pwd
import socket
import subprocess
import tempfile
import threading
import time
from http.server import ThreadingHTTPServer

from qt_xvfb import Desktop, X, child, fingerprint, private_display, window

spec = importlib.util.spec_from_file_location("review_fixture", Path(__file__).with_name("check-tool-review.py"))
fixture = importlib.util.module_from_spec(spec)
spec.loader.exec_module(fixture)


def check(binary, out, scenario):
    out.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="qt-review-") as tmp, private_display(60) as (display, d), \
            ThreadingHTTPServer(("127.0.0.1", 0), fixture.Provider) as server:
        server.calls = []
        threading.Thread(target=server.serve_forever, daemon=True).start()
        root = Path(tmp)
        project, home = root / "project-first", root / "agent"
        project.mkdir()
        home.mkdir()
        source = project / "A.rs"
        before = b"before\noldA\nafter\n"
        source.write_bytes(before)
        (home / "models.json").write_text(json.dumps({"providers": {"openrouter": {
            "apiKey": "fixture", "baseUrl": f"http://127.0.0.1:{server.server_port}"}}}))
        (home / "settings.json").write_text(json.dumps({
            "defaultProvider": "openrouter", "defaultModel": "test/model", "retry": {"enabled": False}}))
        env = dict(HOME=tmp, PATH=os.environ["PATH"], DISPLAY=display,
                   QT_CODING_AGENT_DIR=str(home), XDG_RUNTIME_DIR=tmp, WGPU_BACKEND="vulkan")
        with child([binary, "--cwd", project, "--no-extensions", "--queue-mutations",
                    "--model", "openrouter/test/model"], env=env, cwd=project) as app:
            ui = Desktop(d, window(display, app))
            X.XResizeWindow(d, ui.win, 1320, 990)
            X.XFlush(d)
            time.sleep(1.5)

            def shot(name):
                time.sleep(.55)
                path = out / (name + ".png")
                subprocess.run(["import", "-display", display, "-window", hex(ui.win), path], check=True)
                return path

            def words(name):
                return subprocess.check_output(["tesseract", shot(name), "stdout"],
                                               text=True, stderr=subprocess.DEVNULL)

            def click(label, occurrence=0):
                path = shot("locate-" + label.lower().replace(" ", "-"))
                tsv = subprocess.check_output(["tesseract", path, "stdout", "tsv"],
                                              text=True, stderr=subprocess.DEVNULL)
                rows = [r for r in csv.DictReader(io.StringIO(tsv), delimiter="\t")
                        if any(c.isalnum() for c in r["text"])]
                wanted = label.lower().split()
                found = []
                for r in rows:
                    if "".join(c for c in r["text"].lower() if c.isalnum()) == "".join(wanted):
                        found.append((int(r["left"]) + int(r["width"])//2,
                                      int(r["top"]) + int(r["height"])//2))
                for i in range(len(rows) - len(wanted) + 1):
                    if [r["text"].lower().strip(".,…") for r in rows[i:i+len(wanted)]] == wanted:
                        r = rows[i]
                        found.append((int(r["left"]) + int(r["width"])//2,
                                      int(r["top"]) + int(r["height"])//2))
                assert len(found) > occurrence, (label, path)
                ui.click(*found[occurrence])
                time.sleep(.5)

            def wait_calls(count):
                deadline = time.monotonic() + 25
                while len(server.calls) < count:
                    assert time.monotonic() < deadline, (count, len(server.calls))
                    time.sleep(.2)

            ui.click(1036, 105)
            time.sleep(.6)
            ui.click(1100, 850)
            for c in "Edit A":
                ui.key("space" if c == " " else c.lower(), "Shift_L" if c.isupper() else None)
                time.sleep(.025)
            ui.key("Return")
            wait_calls(2)
            assert source.read_bytes() == before
            ui.click(195, 975)
            time.sleep(.7)
            ui.click(226, 110)
            time.sleep(.7)
            click("Review")
            click("Approve")
            deadline = time.monotonic() + 10
            while source.read_bytes() != before.replace(b"oldA", b"NEWA"):
                assert time.monotonic() < deadline, "Approval did not apply"
                time.sleep(.2)
            applied = source.read_bytes()
            assert "Continue" in words("applied"), "Continue missing for idle owner"
            calls_before = len(server.calls)
            if scenario == "success":
                ui.key("Escape")
                time.sleep(.4)
                ui.key("Escape")
                time.sleep(.4)
                ui.key("r", "Control_L")  # Open Threads and create a different conversation.
                time.sleep(.6)
                ui.click(438, 33)  # Close the Activity queue overlay.
                time.sleep(.6)
                click("New thread")
                time.sleep(1)
                ui.click(1000, 66)
                time.sleep(.5)
                ui.click(1090, 105)
                time.sleep(.6)
                other = words("other-thread")
                assert "Reviewed change applied" not in other and "Continue Undo" not in other, other
                ui.key("Left", "Alt_L")
                time.sleep(1)
                ui.click(1000, 66)
                time.sleep(.5)
                ui.click(1090, 105)
                time.sleep(.6)
            elif scenario == "stale":
                source.write_bytes(b"external change\n")
            elif scenario == "revoked":
                ui.click(1036, 105)
                time.sleep(.6)
                ui.click(1196, 148)
                time.sleep(.5)
                ui.click(1100, 200)
                time.sleep(.8)
                click("Tools")
                click("Disable all")
                assert "0 of 22 tools enabled" in words("revoked-tools")
                ui.click(1000, 66)  # Return from Settings to Companion.
                time.sleep(.6)
                ui.click(1090, 105)
                time.sleep(.7)
            ready = words("before-continue")
            assert "Reviewed change applied" in ready and "Continue" in ready, ready
            click("Continue")
            if scenario == "success":
                wait_calls(calls_before + 1)
                request = server.calls[-1]
                assert "Continue from the current files without repeating" in json.dumps(request["messages"]), request
                assert source.read_bytes() == applied
                shot("continued")
            else:
                time.sleep(2)
                assert len(server.calls) == calls_before, "Refused continuation sent a provider request"
                assert source.read_bytes() == (b"external change\n" if scenario == "stale" else applied)
                ui.click(1036, 105)  # Notices are rendered in Chat.
                time.sleep(.6)
                refused = words("refused")
                expected = ("changed after commit",) if scenario == "stale" else ("permissions changed", "Thread changed")
                assert any(s in " ".join(refused.split()) for s in expected), refused
            (out / "result.json").write_text(json.dumps({
                "binary_sha256": fingerprint(binary), "scenario": scenario,
                "provider_calls_before_continue": calls_before, "provider_calls": len(server.calls),
                "file_preserved": True,
            }, indent=2))
        server.shutdown()


def check_remote(binary, out, worker):
    """A remote edit must be refused at approval, including after restart."""
    out.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="qt-review-ssh-", dir="/tmp") as tmp, \
            private_display(60) as (display, d), \
            ThreadingHTTPServer(("127.0.0.1", 0), fixture.Provider) as server:
        root = Path(tmp)
        home, agent, project, remote, remote_home, cache = [root / p for p in
            ("home", "agent", "project-first", "remote", "remote-home", "cache")]
        for path in (home / ".ssh", agent, project, remote, remote_home, cache):
            path.mkdir(parents=True)
        (home / ".ssh").chmod(0o700)
        original = b"before\noldA\nafter\n"
        source = remote / "A.rs"
        source.write_bytes(original)
        for key in ("host", "client"):
            subprocess.run(["ssh-keygen", "-q", "-t", "ed25519", "-N", "", "-f", root / key], check=True)
        with socket.socket() as sock:
            sock.bind(("127.0.0.1", 0))
            port = sock.getsockname()[1]
        key = (root / "host.pub").read_text().split()
        (home / ".ssh/known_hosts").write_text(f"[127.0.0.1]:{port} {key[0]} {key[1]}\n")
        bindir = root / "bin"
        bindir.mkdir()
        (bindir / "qt-cli").symlink_to(worker.resolve(strict=True))
        commands = out / "ssh-commands.log"
        commands.write_text("")
        wrapper = root / "ssh-command"
        wrapper.write_text(f"#!/bin/sh\nexport PATH='{bindir}:/usr/bin:/bin' HOME='{remote_home}' "
            f"XDG_CACHE_HOME='{cache}' QT_CODING_AGENT_DIR='{remote_home}'\n"
            f"printf '%s\\n' \"$SSH_ORIGINAL_COMMAND\" >> '{commands}'\n"
            'if [ "$SSH_ORIGINAL_COMMAND" = internal-sftp ]; then exec /usr/lib/openssh/sftp-server; fi\n'
            'exec /bin/sh -c "$SSH_ORIGINAL_COMMAND"\n')
        wrapper.chmod(0o700)
        config = root / "sshd_config"
        config.write_text(f"""Port {port}
ListenAddress 127.0.0.1
HostKey {root}/host
PidFile {root}/sshd.pid
AuthorizedKeysFile {root}/client.pub
StrictModes no
UsePAM no
PasswordAuthentication no
KbdInteractiveAuthentication no
PubkeyAuthentication yes
AllowUsers {pwd.getpwuid(os.getuid()).pw_name}
Subsystem sftp internal-sftp
ForceCommand {wrapper}
""")
        (agent / "models.json").write_text(json.dumps({"providers": {"openrouter": {
            "apiKey": "fixture", "baseUrl": f"http://127.0.0.1:{server.server_port}"}}}))
        (agent / "settings.json").write_text(json.dumps({"defaultProvider": "openrouter",
            "defaultModel": "test/model", "retry": {"enabled": False}}))
        server.calls = []
        threading.Thread(target=server.serve_forever, daemon=True).start()
        subprocess.run(["/usr/sbin/sshd", "-t", "-f", config], check=True)
        with (out / "sshd.log").open("w") as log, child(
                ["/usr/sbin/sshd", "-D", "-e", "-f", config], stdout=log, stderr=subprocess.STDOUT) as sshd:
            for _ in range(100):
                if sshd.poll() is not None:
                    raise RuntimeError("sshd exited; inspect sshd.log")
                try:
                    with socket.create_connection(("127.0.0.1", port), timeout=.2):
                        break
                except OSError:
                    time.sleep(.05)
            else:
                raise RuntimeError("sshd did not start")
            env = dict(HOME=str(home), PATH=os.environ["PATH"], DISPLAY=display,
                       QT_CODING_AGENT_DIR=str(agent), XDG_RUNTIME_DIR=tmp, WGPU_BACKEND="vulkan")
            with child([binary, "--cwd", project, "--no-extensions", "--queue-mutations", "--model",
                        "openrouter/test/model"], env=env, cwd=project) as app:
                ui = Desktop(d, window(display, app))
                time.sleep(2)
                def shot(name):
                    time.sleep(.6)
                    path = out / (name + ".png")
                    subprocess.run(["import", "-display", display, "-window", hex(ui.win), path], check=True)
                    return path
                def text(name):
                    return subprocess.check_output(["tesseract", shot(name), "stdout"], text=True,
                                                   stderr=subprocess.DEVNULL).lower()
                def click(label):
                    path = shot("locate-" + label.lower().replace(" ", "-"))
                    tsv = subprocess.check_output(["tesseract", path, "stdout", "tsv"], text=True,
                                                  stderr=subprocess.DEVNULL)
                    rows = [r for r in csv.DictReader(io.StringIO(tsv), delimiter="\t")
                            if any(c.isalnum() for c in r["text"])]
                    words = label.lower().split()
                    for i in range(len(rows) - len(words) + 1):
                        if [r["text"].lower().strip(".,…") for r in rows[i:i+len(words)]] == words:
                            r = rows[i]
                            ui.click(int(r["left"]) + int(r["width"])//2, int(r["top"]) + int(r["height"])//2)
                            time.sleep(.5)
                            return
                    raise AssertionError((label, path))
                def field(x, y, value):
                    ui.click(x, y)
                    ui.key("a", "Control_L")
                    for c in value:
                        if c.isupper() or c == "_":
                            ui.key("minus" if c == "_" else c.lower(), "Shift_L")
                        else:
                            ui.key({" ": "space", "/": "slash", "-": "minus", ".": "period"}.get(c, c))
                        time.sleep(.02)
                ui.click(30, 22)
                click("Project settings and SSH")
                ui.click(1050, 105)
                time.sleep(.5)
                ui.click(30, 108)
                for x, y, value in ((120,154,"loopback-project"), (120,216,pwd.getpwuid(os.getuid()).pw_name),
                                    (120,242,"127.0.0.1"), (340,242,str(port)),
                                    (120,268,str(root / "client")), (120,294,str(remote))):
                    field(x, y, value)
                ui.click(90, 322)
                click("Use this folder")
                click("Save")
                ui.click(160, 22)
                time.sleep(.5)
                ui.click(193, 242)
                time.sleep(2)
                assert "remote project" in text("remote-open")
                X.XResizeWindow(d, ui.win, 1320, 990)
                X.XFlush(d)
                time.sleep(1)
                ui.click(1036, 105)
                field(1100, 850, "Edit A")
                shot("remote-prompt")
                ui.key("Return")
                deadline = time.monotonic() + 30
                while len(server.calls) < 2:
                    assert time.monotonic() < deadline, "Remote proposal timed out"
                    time.sleep(.2)
                ui.click(195, 975)
                time.sleep(.7)
                ui.click(226, 110)
                click("Review")
                click("Approve")
                time.sleep(1)
                ui.click(1036, 105)  # Approval errors are shown in Chat.
                result = text("remote-refusal")
                assert "remote file approvals require revision evidence" in " ".join(result.split()), result
                assert source.read_bytes() == original and len(server.calls) == 2
                assert "workspace-agent" in commands.read_text()
            # Opening a new desktop must not execute or replay the pending mutation.
            with child([binary, "--cwd", project, "--no-extensions", "--queue-mutations", "--model",
                        "openrouter/test/model"], env=env, cwd=project) as app:
                ui = Desktop(d, window(display, app))
                time.sleep(2)
                ui.click(160, 22)
                time.sleep(.5)
                ui.click(193, 242)
                time.sleep(2)
                assert "remote project" in text("remote-reopened")
                assert source.read_bytes() == original and len(server.calls) == 2
            (out / "result.json").write_text(json.dumps({"binary_sha256": fingerprint(binary),
                "remote_worker": True, "approval_refused": True, "remote_bytes_unchanged": True,
                "provider_posts_before_and_after_restart": 2}, indent=2))
        server.shutdown()


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("binary", type=Path)
    p.add_argument("output", type=Path)
    p.add_argument("--scenario", choices=("success", "stale", "revoked", "all"), default="all")
    p.add_argument("--remote-worker", type=Path, help="Run the loopback SSH refusal gate using this qt-cli")
    args = p.parse_args()
    if args.remote_worker:
        check_remote(args.binary.resolve(strict=True), args.output.resolve(), args.remote_worker)
        print("PASS remote refusal", flush=True)
        raise SystemExit(0)
    for scenario in (("success", "stale", "revoked") if args.scenario == "all" else (args.scenario,)):
        check(args.binary.resolve(strict=True), args.output.resolve() / scenario, scenario)
        print("PASS", scenario, flush=True)
