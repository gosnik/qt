"""Exercise SSH project setup on Xvfb against disposable OpenSSH on loopback or in a separate Linux VM."""

import argparse
from contextlib import contextmanager
import csv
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
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

from qt_xvfb import Desktop, X, XT, child, fingerprint, private_display, window


class Provider(BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def do_GET(self):
        self.send_response(200)
        self.end_headers()
        self.wfile.write(json.dumps({"data": [{"id": "test/model", "context_length": 32000}]}).encode())

    def do_POST(self):
        request = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        self.server.requests.append(request)
        self.send_response(200)
        self.send_header("Content-Type", "text/event-stream")
        self.end_headers()
        def event(delta, reason=None):
            value = {"choices": [{"index": 0, "delta": delta, "finish_reason": reason}]}
            self.wfile.write(("data: " + json.dumps(value) + "\n\n").encode())
            self.wfile.flush()
        event({"role": "assistant"})
        if request["messages"][-1]["role"] != "tool":
            event({"tool_calls": [{"index": 0, "id": "remote-read", "type": "function",
                                   "function": {"name": "read", "arguments": json.dumps({"path": "readme.md"})}}]})
            event({}, "tool_calls")
        else:
            event({"content": "Remote fixture read complete."}, "stop")
        self.wfile.write(b"data: [DONE]\n\n")


@contextmanager
def provider():
    with ThreadingHTTPServer(("127.0.0.1", 0), Provider) as server:
        server.requests = []
        threading.Thread(target=server.serve_forever, daemon=True).start()
        try:
            yield server
        finally:
            server.shutdown()


def check(binary, output, worker=None, no_worker=False, extended=False, offline=False, guest_kernel=None):
    output.mkdir(parents=True, exist_ok=True)
    user = pwd.getpwuid(os.getuid()).pw_name
    with tempfile.TemporaryDirectory(prefix="qtssh", dir="/tmp") as tmp, provider() as server:
        root = Path(tmp)
        home, agent, project, remote = (
            root / x for x in ("home", "agent", "project-first", "remote")
        )
        for path in (home / ".ssh", agent, project):
            path.mkdir(parents=True)
        (home / ".ssh").chmod(0o700)
        if guest_kernel is None:
            (remote / "subfolder").mkdir(parents=True)
            (remote / "readme.md").write_text("Loopback remote fixture\n")
        (project / "local.rs").write_text("fn local_fixture() {}\n")
        denied = remote / "denied"
        if extended:
            assert worker and os.getuid() != 0, "Extended permission test needs a non-root user and worker"
            for i in range(90):
                (remote / f"folder-{i:03}").mkdir()
            denied.mkdir(mode=0o000)
        for key in ("host", "client", "bad"):
            subprocess.run(
                ["ssh-keygen", "-q", "-t", "ed25519", "-N", "", "-f", root / key],
                check=True,
            )
        (root / "authorized_keys").write_bytes((root / "client.pub").read_bytes())
        with socket.socket() as sock:
            sock.bind(("127.0.0.1", 0))
            port = sock.getsockname()[1]
        config = root / "sshd_config"
        forced = ""
        worker_log = output / "worker-commands.log"
        if worker or no_worker:
            worker_log.write_text("")
        if worker or no_worker:
            bindir = root / "bin"
            bindir.mkdir()
            if worker:
                (bindir / "qt-cli").symlink_to(worker.resolve(strict=True))
            else:
                import shutil
                assert shutil.which("qt-cli", path="/usr/bin:/bin") is None, "System qt-cli would defeat fallback"
            remote_home = root / "remote-agent"
            remote_home.mkdir()
            remote_user_home = root / "remote-home"
            remote_cache = root / "remote-cache"
            remote_user_home.mkdir()
            remote_cache.mkdir()
            wrapper = root / "ssh-command"
            wrapper.write_text(
                "#!/bin/sh\n"
                f"export PATH='{bindir}:/usr/bin:/bin' QT_CODING_AGENT_DIR='{remote_home}'\n"
                f"export HOME='{remote_user_home}' XDG_CACHE_HOME='{remote_cache}'\n"
                f"printf '%s\\n' \"$SSH_ORIGINAL_COMMAND\" >> '{worker_log}'\n"
                'if [ "$SSH_ORIGINAL_COMMAND" = internal-sftp ]; then exec /usr/lib/openssh/sftp-server; fi\n'
                'exec /bin/sh -c "$SSH_ORIGINAL_COMMAND"\n'
            )
            wrapper.chmod(0o700)
            forced = f"ForceCommand {wrapper}\n"
        config.write_text(f"""Port {port}
ListenAddress 127.0.0.1
HostKey {root}/host
PidFile {root}/sshd.pid
AuthorizedKeysFile {root}/authorized_keys
StrictModes no
UsePAM no
PasswordAuthentication no
KbdInteractiveAuthentication no
PubkeyAuthentication yes
AllowUsers {user}
Subsystem sftp internal-sftp
LogLevel VERBOSE
{forced}""")
        key = (root / "host.pub").read_text().split()
        (home / ".ssh" / "known_hosts").write_text(
            f"[127.0.0.1]:{port} {key[0]} {key[1]}\n"
        )
        (agent / "models.json").write_text(
            json.dumps(
                {
                    "providers": {
                        "openrouter": {
                            "apiKey": "fixture",
                            "baseUrl": f"http://127.0.0.1:{server.server_port}" if extended or offline else "http://127.0.0.1:9",
                        }
                    }
                }
            )
        )
        (agent / "settings.json").write_text(
            json.dumps({"defaultProvider": "openrouter", "defaultModel": "test/model"})
        )
        if guest_kernel:
            from qt_ssh_guest import guest_command
            command = guest_command(guest_kernel.resolve(strict=True), root, user, port)
            assert not remote.exists(), "Guest fixture must not be mounted on the host"
        else:
            subprocess.run(["/usr/sbin/sshd", "-t", "-f", config], check=True)
            command = ["/usr/sbin/sshd", "-D", "-e", "-f", config]
        with (
            (output / "sshd.log").open("w") as log,
            child(
                command,
                stdout=log,
                stderr=subprocess.STDOUT,
            ) as sshd,
            private_display(60) as (display, d),
        ):
            for _ in range(240 if guest_kernel else 100):
                if sshd.poll() is not None:
                    raise RuntimeError("Disposable sshd exited; inspect sshd.log")
                try:
                    with socket.create_connection(("127.0.0.1", port), timeout=0.2) as client:
                        if guest_kernel and not client.recv(256).startswith(b"SSH-"):
                            time.sleep(.1)
                            continue
                        break
                except OSError:
                    time.sleep(0.05)
            else:
                raise RuntimeError("Disposable sshd did not start")
            if guest_kernel:
                probe = subprocess.check_output([
                    "ssh", "-F", "/dev/null", "-p", str(port), "-i", str(root / "client"),
                    "-o", "IdentitiesOnly=yes", "-o", "BatchMode=yes",
                    "-o", f"UserKnownHostsFile={home}/.ssh/known_hosts",
                    "-o", "StrictHostKeyChecking=yes", f"{user}@127.0.0.1",
                    f"cd '{remote}' && test -d subfolder && cat /proc/sys/kernel/random/boot_id",
                ], text=True, timeout=15).strip()
                assert probe and probe != Path("/proc/sys/kernel/random/boot_id").read_text().strip()
                assert not remote.exists()
                (output / "guest.json").write_text(json.dumps({
                    "independent_boot": True, "guest_only_project": True,
                    "kernel_sha256": fingerprint(guest_kernel), "qt_sha256": fingerprint(binary),
                }, indent=2))
            if worker:
                # Exercise the actual restricted worker over the same SSH connection.
                def probe(expected, refresh=False):
                    command = [
                        "ssh", "-F", "/dev/null", "-T", "-p", str(port),
                        "-i", str(root / "client"), "-o", "IdentitiesOnly=yes",
                        "-o", f"UserKnownHostsFile={home}/.ssh/known_hosts",
                        "-o", "StrictHostKeyChecking=yes", "-o", "BatchMode=yes",
                        f"{user}@127.0.0.1",
                        f"cd '{remote}' && exec qt-cli workspace-agent",
                    ]
                    with subprocess.Popen(command, stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                                          stderr=subprocess.PIPE, text=True) as process:
                        import select
                        def frame():
                            if not select.select([process.stdout], [], [], 30)[0]:
                                process.kill()
                                raise RuntimeError("Remote worker frame timed out")
                            return json.loads(process.stdout.readline())
                        ready = frame()
                        assert ready["type"] == "ready", ready
                        names = {spec["name"] for spec in ready["tools"]}
                        assert {"read", "symbol"} <= names, names
                        def call(id, tool, arguments):
                            process.stdin.write(json.dumps({"id": id, "tool": tool, "arguments": arguments}) + "\n")
                            process.stdin.flush()
                            while True:
                                result = frame()
                                if result["type"] == "result":
                                    assert result["id"] == id, result
                                    return result
                        result = call(1, "read", {"path": "readme.md"})
                        assert result["id"] == 1 and expected in json.dumps(result["output"]), result
                        if not refresh:
                            result = call(2, "symbol", {"name": "second_beacon", "file": "beacon.rs"})
                            payload = json.loads(result["output"]["content"][0]["text"])
                            assert payload["index"]["snapshot_loaded"], payload
                            assert any(s["name"] == "second_beacon" for s in payload["symbols"]), payload
                        if refresh:
                            source = remote / "beacon.rs"
                            source.write_text("pub fn first_beacon() {}\n")
                            # The worker scans periodically. Query the same
                            # channel until the new source has been indexed.
                            def wait_symbol(start_id, name):
                                deadline = time.monotonic() + 50
                                request_id = start_id
                                while time.monotonic() < deadline:
                                    result = call(request_id, "symbol", {"name": name, "file": "beacon.rs"})
                                    request_id += 1
                                    output = result["output"]
                                    # The index tool returns its structured result
                                    # in the output field. Do not match the query
                                    # string itself as evidence of an indexed symbol.
                                    payload = json.loads(output["content"][0]["text"])
                                    symbols = payload.get("symbols", [])
                                    if any(s.get("name") == name for s in symbols):
                                        return request_id
                                    time.sleep(1)
                                raise AssertionError(f"Symbol {name} not indexed: {output}")
                            next_id = wait_symbol(2, "first_beacon")
                            source.write_text("pub fn second_beacon() {}\n")
                            wait_symbol(next_id, "second_beacon")
                            (remote / "readme.md").write_text("Refreshed remote beacon\n")
                            result = call(next_id + 100, "read", {"path": "readme.md"})
                            assert "Refreshed remote beacon" in json.dumps(result["output"]), result
                        process.stdin.close()
                        assert process.wait(timeout=10) == 0
                probe("Loopback remote fixture", refresh=True)
                probe("Refreshed remote beacon")
                assert any((remote_home / "index").glob("*")), "Remote index cache missing"
                (output / "worker-protocol.json").write_text(json.dumps({
                    "ready": True, "read_after_refresh": True, "same_worker_reuse": True,
                    "indexed_symbol_after_idle_change": True, "index_cache": True,
                    "snapshot_loaded_on_restart": True,
                    "scope": "loopback SSH, disposable remote agent home"
                }, indent=2))
                worker_log.write_text("")
                if extended:
                    (remote / "readme.md").write_text("Desktop remote tool fixture\n")
            env = dict(
                HOME=str(home),
                PATH=os.environ["PATH"],
                DISPLAY=display,
                QT_CODING_AGENT_DIR=str(agent),
                XDG_RUNTIME_DIR=str(root),
                WGPU_BACKEND="vulkan",
            )
            with child(
                [
                    binary,
                    "--cwd",
                    project,
                    "--no-extensions",
                    "--model",
                    "openrouter/test/model",
                ],
                env=env,
                cwd=project,
            ) as app:
                ui = Desktop(d, window(display, app))
                time.sleep(2)

                def shot(name):
                    time.sleep(0.8)
                    path = output / f"{name}.png"
                    subprocess.run(
                        ["import", "-display", display, "-window", hex(ui.win), path],
                        check=True,
                    )
                    return subprocess.check_output(
                        ["tesseract", path, "stdout"],
                        text=True,
                        stderr=subprocess.DEVNULL,
                    ).lower()

                def locate_label(label):
                    time.sleep(0.4)
                    path = output / "_locate.png"
                    subprocess.run(
                        ["import", "-display", display, "-window", hex(ui.win), path],
                        check=True,
                    )
                    rows = list(
                        csv.DictReader(
                            io.StringIO(
                                subprocess.check_output(
                                    ["tesseract", path, "stdout", "tsv"],
                                    text=True,
                                    stderr=subprocess.DEVNULL,
                                )
                            ),
                            delimiter="\t",
                        )
                    )
                    words = label.lower().split()
                    for i in range(len(rows) - len(words) + 1):
                        group = rows[i : i + len(words)]
                        if [r["text"].lower() for r in group] == words:
                            row = group[0]
                            return (
                                int(row["left"]) + int(row["width"]) // 2,
                                int(row["top"]) + int(row["height"]) // 2,
                            )
                    raise AssertionError(f"Visible control not found: {label}")

                def click_label(label):
                    ui.click(*locate_label(label))

                def type_text(text):
                    for char in text:
                        if char == "_" or char.isupper():
                            ui.key("minus" if char == "_" else char.lower(), "Shift_L")
                        else:
                            ui.key(
                                {
                                    " ": "space",
                                    "/": "slash",
                                    "-": "minus",
                                    ".": "period",
                                }.get(char, char)
                            )
                        time.sleep(0.02)

                def field(x, y, text):
                    ui.click(x, y)
                    ui.key("a", "Control_L")
                    type_text(text)

                def form(identity, requested_port):
                    field(120, 154, "loopback-project")
                    field(120, 216, user)
                    field(120, 242, "127.0.0.1")
                    field(340, 242, str(requested_port))
                    field(120, 268, str(root / identity))
                    field(120, 294, str(remote))

                ui.click(30, 22)
                time.sleep(0.3)
                click_label("Project settings and SSH")
                time.sleep(0.6)
                ui.click(1050, 105)
                time.sleep(0.4)
                ui.click(30, 108)
                form("bad", 0)
                ui.click(90, 322)
                assert "65535" in shot("validation")
                field(340, 242, str(port))
                ui.click(90, 322)
                time.sleep(1)
                assert "authentication rejected" in shot("auth-error")
                click_label("Cancel")
                field(120, 268, str(root / "client"))
                ui.click(90, 322)
                time.sleep(1)
                assert ("folder-000" if extended else "subfolder") in shot("browse")
                if extended:
                    click_label("folder-000")
                    shot("long-first")
                    click_label("Up")
                    time.sleep(.8)
                    XT.XTestFakeMotionEvent(d, -1, 700, 500, 0)
                    X.XFlush(d)
                    for _ in range(90):
                        XT.XTestFakeButtonEvent(d, 5, 1, 0)
                        XT.XTestFakeButtonEvent(d, 5, 0, 0)
                        X.XFlush(d)
                        time.sleep(.015)
                    assert "folder-089" in shot("long-bottom")
                    click_label("folder-089")
                    time.sleep(.8)
                    click_label("Up")
                    time.sleep(.8)
                    go_x, go_y = locate_label("Go")
                    field(go_x - 100, go_y, str(denied))
                    shot("unconfirmed-path")
                    ui.click(570, 720)  # Old loaded folder must not be confirmed.
                    assert "browse remote folders" in shot("unconfirmed-refused")
                    click_label("Go")
                    time.sleep(1)
                    error = shot("permission-error")
                    assert "could not list remote folders" in error and "permission denied" in error, error
                    field(600, 210, str(remote))  # Path field in the error-state dialog.
                    ui.key("Return")  # Keyboard navigation to the typed folder.
                    time.sleep(1)
                    XT.XTestFakeMotionEvent(d, -1, 700, 500, 0)
                    X.XFlush(d)
                    for _ in range(100):
                        XT.XTestFakeButtonEvent(d, 4, 1, 0)
                        XT.XTestFakeButtonEvent(d, 4, 0, 0)
                        X.XFlush(d)
                        time.sleep(.01)
                    time.sleep(.5)
                    assert "folder-000" in shot("browse-recovered")
                click_label("folder-000" if extended else "subfolder")
                shot("subfolder")
                click_label("Use this folder")
                confirmed = shot("folder-confirmed")
                assert ("folder-000" if extended else "subfolder") in confirmed, confirmed
                ui.click(90, 322)  # Reopen without saving the project.
                time.sleep(1)
                ui.key("Escape")
                cancelled = shot("cancel")
                assert "loopbackproject" in cancelled.replace("-", "").replace(" ", "") and "browse remote" in cancelled, cancelled
                ui.click(50, 488)  # Cancel the underlying project form.
                assert "loopback-project" not in shot("form-cancel")
                ui.click(1050, 105)
                time.sleep(0.4)
                ui.click(30, 108)
                form("client", port)
                ui.click(90, 322)
                time.sleep(1)
                assert ("folder-000" if extended else "subfolder") in shot("reconnected")
                click_label("Use this folder")
                click_label("Save")
                saved = shot("saved")
                assert "127.0.0.1" in saved and "use ssh remote" not in saved, saved
                if offline:
                    sshd.terminate()
                    sshd.wait(timeout=10)
                    ui.key("k", "Control_L")
                    time.sleep(.5)
                    type_text("local.rs")
                    ui.key("Return")
                    time.sleep(1)
                    shot("offline-local-open")
                    ui.click(500, 215)
                    ui.key("Home", "Control_L")
                    ui.key("x")
                    shot("offline-local-edited")
                    ui.click(160,22)
                    time.sleep(.5)
                    shot("offline-project-menu")
                    ui.click(193,242)
                    time.sleep(4)
                    result = shot("offline-switch-result")
                    assert "ssh project unavailable" in result, result
                    assert "localrs" in result.replace(".", "") and "xfn local_fixture" in result, result
                    assert (project / "local.rs").read_text() == "fn local_fixture() {}\n"
                    print("OFFLINE unavailable preserved local buffer")
                    return
                ui.click(160, 22)
                time.sleep(0.4)
                shot("project-menu")
                ui.click(193, 242)
                time.sleep(2)
                assert "remote project" in shot("remote-open")
                if worker:
                    time.sleep(1)
                    commands = worker_log.read_text()
                    assert "workspace-agent" in commands, commands
                    (output / "worker-desktop-commands.log").write_text(commands)
                elif no_worker:
                    time.sleep(1)
                    commands = worker_log.read_text()
                    assert "workspace-agent" in commands, commands
                    (output / "worker-desktop-commands.log").write_text(commands)
                    (output / "fallback.json").write_text(json.dumps({
                        "remote_cli_unavailable": True, "remote_project_opened": True,
                        "scope": "loopback SSH with empty private bin and isolated home"
                    }, indent=2))
                if extended:
                    ui.click(1036, 105)  # Companion Chat
                    time.sleep(.6)
                    ui.click(1100, 750)
                    type_text("Read readme.md on the remote host")
                    shot("remote-prompt")
                    ui.key("Return")
                    deadline = time.monotonic() + 30
                    while len(server.requests) < 2:
                        if time.monotonic() >= deadline:
                            shot("remote-timeout")
                            raise AssertionError(f"Remote tool request did not complete: {len(server.requests)} posts")
                        time.sleep(.2)
                    messages = server.requests[1]["messages"]
                    tool = next((m for m in messages if m["role"] == "tool"), None)
                    assert tool and tool["content"] == "Desktop remote tool fixture", messages
                    assert any(t["function"]["name"] == "read" for t in server.requests[0]["tools"])
                    time.sleep(1)
                    shot("remote-tool-result")
                    (output / "remote-tool.json").write_text(json.dumps({
                        "loopback_posts": len(server.requests), "tool": "read",
                        "remote_file_marker_in_tool_result": True
                    }, indent=2))
                ui.click(160, 22)
                time.sleep(0.4)
                ui.click(180, 218)
                assert "project-first" in shot(
                    "local-return"
                ) or "projectfirst" in shot("local-return")
    print(f"SSH desktop probe passed: {fingerprint(binary)}; evidence in {output}")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("output", type=Path)
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--worker", type=Path, help="Real qt-cli binary for the loopback worker")
    mode.add_argument("--no-worker", action="store_true", help="Verify fallback without a remote qt-cli")
    mode.add_argument("--guest-kernel", type=Path, help="Boot a separate disposable Linux guest for the desktop SSH gate")
    parser.add_argument("--extended", action="store_true", help="Exercise long folder lists, denied access and a remote tool via loopback")
    parser.add_argument("--offline", action="store_true", help="Verify local editor survives unavailable SSH host")
    args = parser.parse_args()
    if args.extended and not args.worker:
        parser.error("--extended requires --worker")
    check(args.binary.resolve(strict=True), args.output.resolve(), args.worker, args.no_worker, args.extended, args.offline, args.guest_kernel)
