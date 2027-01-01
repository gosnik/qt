#!/usr/bin/python3
"""Exercise the desktop composer on a private native GNOME Wayland seat."""
import argparse
from contextlib import ExitStack
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import threading
import time

from qt_xvfb import child, fingerprint


class Provider(BaseHTTPRequestHandler):
    def log_message(self, *_):
        pass

    def do_GET(self):
        data = ({"total_credits": 50, "total_usage": 0} if self.path == "/credits" else
                [{"id": "test/model", "context_length": 32000,
                  "architecture": {"input_modalities": ["text"]}}])
        self.send_response(200)
        self.send_header("Content-Type", "application/json")
        self.end_headers()
        self.wfile.write(json.dumps({"data": data}).encode())

    def do_POST(self):
        if self.path != "/chat/completions":
            self.send_error(404)
            return
        body = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        self.server.turns.append(body)
        self.send_response(200)
        self.send_header("Content-Type", "text/event-stream")
        self.end_headers()
        self.wfile.write(b'data: {"choices":[{"index":0,"delta":{"role":"assistant","content":"Read."}}]}\n\n'
                         b'data: {"choices":[{"index":0,"delta":{},"finish_reason":"stop"}]}\n\ndata: [DONE]\n\n')


def run(binary, out):
    import gi
    gi.require_version("Atspi", "2.0")
    from gi.repository import Atspi
    from qt_mutter import private_mutter
    Atspi.init()
    desktop = Atspi.get_desktop(0)
    subprocess.run(["gdbus", "call", "--session", "--dest", "org.a11y.Bus",
                    "--object-path", "/org/a11y/bus", "--method",
                    "org.freedesktop.DBus.Properties.Set", "org.a11y.Status",
                    "IsEnabled", "<true>"], check=True, stdout=subprocess.DEVNULL)
    out.mkdir(parents=True, exist_ok=True)
    with (tempfile.TemporaryDirectory() as tmp, ExitStack() as stack,
          ThreadingHTTPServer(("127.0.0.1", 0), Provider) as server):
        server.turns = []
        threading.Thread(target=server.serve_forever, daemon=True).start()
        root = Path(tmp) / "project-first"
        root.mkdir()
        notes = root / "notes.md"
        notes.write_text("WAYLAND-FILE-BEACON\n")
        original = notes.read_bytes()
        home = Path(tmp) / "agent"
        home.mkdir()
        (home / "models.json").write_text(json.dumps({"providers": {
            "openrouter": {"apiKey": "fixture", "baseUrl": f"http://127.0.0.1:{server.server_port}"}}}))
        (home / "settings.json").write_text(json.dumps({
            "defaultProvider": "openrouter", "defaultModel": "test/model", "retry": {"enabled": False}}))
        env, seat = stack.enter_context(private_mutter(desktop))
        env.update(QT_CODING_AGENT_DIR=str(home), WGPU_BACKEND="vulkan",
                   WGPU_FORCE_FALLBACK_ADAPTER="1")
        app = stack.enter_context(child([binary, "--cwd", root, "--model",
                                         "openrouter/test/model", "--no-extensions"], env=env))
        seat.attach(app)
        time.sleep(1.5)

        def nodes(node):
            yield node
            for i in range(node.get_child_count()):
                yield from nodes(node.get_child_at_index(i))

        def find(predicate, label, timeout=10):
            deadline = time.monotonic() + timeout
            last = []
            while time.monotonic() < deadline:
                seat.check()
                frame = seat.focused()
                if frame:
                    from gi.repository import GLib
                    try:
                        last = []
                        for n in nodes(frame):
                            last.append((n.get_role_name(), n.get_name()))
                            if predicate(n):
                                return n
                    except GLib.Error:
                        pass  # The accessibility tree changed during a redraw.
                time.sleep(.2)
            (out / "accessibility-tree.json").write_text(json.dumps(last, ensure_ascii=False, indent=2))
            raise RuntimeError(f"Missing {label}; see accessibility-tree.json")

        def named(name, roles):
            return find(lambda n: n.get_name().strip() == name and n.get_role_name() in roles,
                        f"{name} {roles}")

        def activate(node):
            if not Atspi.Action.do_action(node, 0):
                raise RuntimeError("Accessibility action failed")

        # Open the persistent Assistant pane via its accessible tab/button.
        def chat_state():
            deadline = time.monotonic() + 8
            from gi.repository import GLib
            while time.monotonic() < deadline:
                seat.check()
                send = chat = None
                try:
                    for n in nodes(seat.focused()):
                        role, name = n.get_role_name(), n.get_name().strip()
                        if role == "button" and name == "Send":
                            send = n
                        if role in ("button", "toggle button") and name == "Chat":
                            chat = n
                except GLib.Error:
                    time.sleep(.2)
                    continue
                if send is not None:
                    return True, None
                if chat is not None:
                    return False, chat
                time.sleep(.2)
            raise RuntimeError("Neither Send nor Chat is available")

        open_chat, chat = chat_state()
        if not open_chat:
            activate(chat)
            named("Send", ("button",))
        composer = named("Message qt", ("entry",))
        if not Atspi.Component.grab_focus(composer):
            raise RuntimeError("Cannot focus composer")

        def verify(text, caret=None, selection=None):
            def match(n):
                if (n.get_role_name() != "entry" or n.get_name().strip() != "Message qt"
                        or not n.get_state_set().contains(Atspi.StateType.FOCUSED)):
                    return False
                count = Atspi.Text.get_character_count(n)
                if Atspi.Text.get_text(n, 0, count) != text:
                    return False
                if caret is not None and Atspi.Text.get_caret_offset(n) != caret:
                    return False
                bounds = None
                if Atspi.Text.get_n_selections(n):
                    selected = Atspi.Text.get_selection(n, 0)
                    bounds = (selected.start_offset, selected.end_offset)
                return bounds == selection
            return find(match, f"focused composer with {len(text)} characters")

        def type_text(text):
            symbols = {" ": ("space", None), "@": ("2", "Shift_L"),
                       ".": ("period", None), "/": ("slash", None)}
            for c in text:
                key, mod = symbols.get(c, (c, None))
                seat.key(key, mod)

        verify("", 0)
        type_text("read @notes.md")
        verify("read @notes.md", 14)
        seat.key("Home", None)
        verify("read @notes.md", 0)
        for i in range(1, 5):
            seat.key("Right", "Shift_L")
            verify("read @notes.md", i, (0, i))
        type_text("check")
        focused = verify("check @notes.md", 5)
        accessible_name = focused.get_name().strip()
        assert accessible_name == "Message qt"
        assert not server.turns
        seat.key("Return", None)
        for _ in range(100):
            if server.turns:
                break
            time.sleep(.1)
        assert len(server.turns) == 1, len(server.turns)
        users = [m["content"] for m in server.turns[0]["messages"] if m["role"] == "user"]
        body = json.dumps(users, ensure_ascii=False)
        assert body.count("WAYLAND-FILE-BEACON") == 1, body
        assert "check" in body and "notes.md" in body, body
        assert notes.read_bytes() == original
        report = {"binary_sha256": fingerprint(binary), "native_wayland": True,
                  "accessible_name": accessible_name, "focused_selection": [0, 4], "prompt": "check @notes.md",
                  "requests": len(server.turns), "file_occurrences": body.count("WAYLAND-FILE-BEACON"),
                  "user_messages": users, "source_unchanged": True}
        (out / "result.json").write_text(json.dumps(report, indent=2) + "\n")
        server.shutdown()
        print("Native Wayland composer selection, submission and file context verified.", flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--inside", action="store_true", help=argparse.SUPPRESS)
    args = parser.parse_args()
    binary = args.binary.resolve(strict=True)
    out = args.output.resolve()
    if args.inside:
        if os.environ.get("QT_PRIVATE_EDITOR_BUS") != "1":
            parser.error("private bus required")
        run(binary, out)
    else:
        with tempfile.TemporaryDirectory() as home:
            env = dict(PATH=os.environ["PATH"], HOME=home, XDG_RUNTIME_DIR=home,
                       GSETTINGS_BACKEND="memory", GIO_USE_VFS="local", LANG="C.UTF-8",
                       QT_PRIVATE_EDITOR_BUS="1")
            if "LD_LIBRARY_PATH" in os.environ:
                env["LD_LIBRARY_PATH"] = os.environ["LD_LIBRARY_PATH"]
            return subprocess.call(["dbus-run-session", "--", sys.executable, __file__,
                                    binary, out, "--inside"], env=env)
    return 0


if __name__ == "__main__":
    sys.exit(main())
