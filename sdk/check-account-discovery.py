"""Exercise cached model discovery and cancelled desktop sign-in on private X11."""

import json
import os
import subprocess
import sys
import tempfile
import threading
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from qt_xvfb import X, XT, Desktop, child, fingerprint, private_display, window


class Gateway(BaseHTTPRequestHandler):
    def do_GET(self):
        self.server.requests.append(self.path)
        body = {"data": [{"id": "test/model"}, {"id": "test/lighthouse"}]}
        if self.path == "/credits":
            token = self.headers.get("Authorization")
            self.server.balances.append(token)
            body = {
                "data": {
                    "total_credits": 50 if token == "Bearer before" else 90,
                    "total_usage": 7.25,
                }
            }
        self.send_response(200)
        self.end_headers()
        self.wfile.write(json.dumps(body).encode())

    def do_POST(self):
        self.server.requests.append("POST")
        self.send_error(403)


def run(binary, out):
    out.mkdir(parents=True, exist_ok=True)
    with (
        tempfile.TemporaryDirectory() as tmp,
        private_display(60) as (display, d),
        ThreadingHTTPServer(("127.0.0.1", 0), Gateway) as server,
    ):
        server.requests = []
        server.balances = []
        threading.Thread(target=server.serve_forever, daemon=True).start()
        home = Path(tmp) / "agent"
        project = Path(tmp) / "project-first"
        home.mkdir()
        project.mkdir()
        env = dict(
            PATH=os.environ["PATH"],
            HOME=tmp,
            QT_CODING_AGENT_DIR=str(home),
            XDG_RUNTIME_DIR=tmp,
            DISPLAY=display,
            WGPU_BACKEND="vulkan",
        )
        gateway = dict(
            apiKey="fixture", baseUrl=f"http://127.0.0.1:{server.server_port}"
        )
        (home / "models.json").write_text(
            json.dumps({"providers": {"openrouter": gateway}})
        )
        (home / "settings.json").write_text(
            json.dumps(dict(defaultProvider="openrouter", defaultModel="test/model"))
        )

        def capture(label):
            time.sleep(0.7)
            path = out / (label + ".png")
            subprocess.run(
                ["import", "-display", display, "-window", hex(ui.win), str(path)],
                check=True,
            )
            return subprocess.check_output(
                ["tesseract", str(path), "stdout"], stderr=subprocess.DEVNULL, text=True
            ).lower()

        for mode in ("fresh", "online", "cached"):
            online = mode == "online"
            server.requests.clear()
            args = [binary, "--cwd", project, "--no-extensions"]
            if not online:
                args.append("--offline")
            with child(args, env=env, cwd=project) as proc:
                ui = Desktop(d, window(display, proc))
                time.sleep(1)
                ui.click(510, 863)
                time.sleep(0.6)
                for ch in "lighthouse":
                    ui.key(ch)
                    time.sleep(0.04)
                observed = capture(mode)
                assert "lighthouse" in observed, observed
                assert ("no matching models" in observed) == (mode == "fresh"), observed
                if online:
                    assert (
                        "/models" in server.requests and "POST" not in server.requests
                    )
                else:
                    assert not server.requests, server.requests
                if mode != "cached":
                    continue
                ui.key("Escape")
                time.sleep(0.4)
                ctrl = X.XKeysymToKeycode(d, X.XStringToKeysym(b"Control_L"))
                XT.XTestFakeKeyEvent(d, ctrl, 1, 0)
                X.XFlush(d)
                time.sleep(0.15)
                ui.key("comma")
                time.sleep(0.15)
                XT.XTestFakeKeyEvent(d, ctrl, 0, 0)
                X.XFlush(d)
                time.sleep(0.5)
                ui.click(1048, 105)
                time.sleep(0.6)
                ui.click(1008, 263)
                for ch in "fixturekey":
                    ui.key(ch)
                    time.sleep(0.05)
                ui.click(984, 290)
                assert "saved" in capture("saved")
                auth = home / "auth.json"
                before = auth.read_bytes()
                assert (
                    json.loads(before)["providers"]["anthropic"]["apiKey"]
                    == "fixturekey"
                )
                for idx, coords in enumerate([(1265, 332), (1265, 332), (976, 417)]):
                    ui.click(*coords)
                    status = capture(f"signin-{idx}")
                    assert "cancel sign-in" in status and "cancelled" not in status, (
                        status
                    )
                    ui.click(985, 289)
                    assert "cancelled" in capture(f"cancel-{idx}")
                    assert auth.read_bytes() == before
                ui.click(1040, 447)
                capture("logout")
                assert "anthropic" not in json.loads(auth.read_text())["providers"]
                assert not server.requests, server.requests
        # Two open projects share persisted credentials. The first project's
        # Companion stays closed during the second project's key replacement.
        sibling = Path(tmp) / "project-second"
        sibling.mkdir()
        shared = Path(tmp) / "shared"
        shared.mkdir()
        env["QT_CODING_AGENT_DIR"] = str(shared)
        (shared / "projects.json").write_text(
            json.dumps({"projects": [{"path": str(p)} for p in (project, sibling)]})
        )
        (shared / "settings.json").write_bytes((home / "settings.json").read_bytes())
        (shared / "models.json").write_text(
            json.dumps({"providers": {"openrouter": {"baseUrl": gateway["baseUrl"]}}})
        )
        auth = shared / "auth.json"
        auth.write_text(
            json.dumps(
                {"version": 1, "providers": {"openrouter": {"apiKey": "before"}}}
            )
        )
        server.balances.clear()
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
        ) as proc:
            ui = Desktop(d, window(display, proc))

            def switch(y):
                ui.click(165, 24)
                time.sleep(0.35)
                ui.click(164, y)
                time.sleep(1.1)

            time.sleep(1)
            ui.click(1050, 64)
            status = capture("first")
            assert "project-first" in status and "42.75" in status, status
            switch(243)
            ui.click(1036, 105)
            time.sleep(0.4)
            ui.click(1090, 750)
            for ch in "/login openrouter":
                ui.key({"/": "slash", " ": "space"}.get(ch, ch))
                time.sleep(0.065)
            ui.key("Return")
            time.sleep(0.8)
            ui.click(980, 284)
            for ch in "after":
                ui.key(ch)
                time.sleep(0.07)
            ui.click(977, 314)
            time.sleep(0.6)
            status = capture("second")
            assert "project-second" in status and "82.75" in status, status
            assert (
                json.loads(auth.read_text())["providers"]["openrouter"]["apiKey"]
                == "after"
            )
            switch(219)
            status = capture("switched-back")
            assert "project-first" in status and "82.75" in status, status
            assert server.balances[-1] == "Bearer after"
            switch(243)
            ui.click(1028, 469)
            time.sleep(0.8)
            assert not json.loads(auth.read_text())["providers"]
            n = len(server.balances)
            switch(219)
            status = capture("logged-out")
            assert "project-first" in status and "credits unavailable" in status, status
            assert n == len(server.balances) and "POST" not in server.requests
        server.shutdown()
    print(
        fingerprint(binary), "fresh/online/cached, cancelled sign-in and logout passed"
    )


if __name__ == "__main__":
    run(Path(sys.argv[1]).resolve(strict=True), Path(sys.argv[2]).resolve())
