"""Isolated headless Wayland desktop for the QT accessibility checks."""
from contextlib import contextmanager
import json
import os
from pathlib import Path
import subprocess as sp
import tempfile
import time

from qt_xvfb import Desktop, child, private_display, window


def surfaces(node):
    if node.get("pid"):
        yield node
    for sub in node.get("nodes", []) + node.get("floating_nodes", []):
        yield from surfaces(sub)


class Wayland:
    def __init__(self, env, server, xdisplay, outer_display):
        self.outer_display = outer_display
        self.xdisplay = xdisplay
        self.env = env
        self.server = server

    def tree(self):
        if self.server.poll() is not None:
            raise RuntimeError("Headless Sway stopped")
        return json.loads(sp.check_output(["swaymsg", "-r", "-t", "get_tree"], env=self.env))

    def attach(self, app, *, expected_rect=None):
        for _ in range(150):
            if app.poll() is not None:
                raise RuntimeError(f"QT exited with {app.returncode}")
            for node in surfaces(self.tree()):
                if (node["pid"] == app.pid and node.get("shell") == "xdg_shell"
                        and node["focused"] and node.get("app_id") == "qt"):
                    if expected_rect and node["rect"] != expected_rect:
                        raise RuntimeError(f"Unexpected native client area: {node['rect']}")
                    self.app = app
                    print("Native Wayland surface:", node["name"], node["rect"], flush=True)
                    return
            time.sleep(0.1)
        raise RuntimeError("QT did not focus its native Wayland window")

    def check(self):
        if self.app.poll() is not None or not any(
            n["pid"] == self.app.pid and n["focused"] for n in surfaces(self.tree())
        ):
            raise RuntimeError("Lost focus on isolated QT surface")

    def click(self, x, y):
        self.check()
        self.xdisplay.click(x, y)


@contextmanager
def private_wayland(*, sample_pixels=False):
    with tempfile.TemporaryDirectory() as tmp, private_display(60) as (name, d):
        root = Path(tmp)
        config = root / "sway.conf"
        # Pixman can pad the X11 output stride, skewing pixel reads when
        # its width is 1320. Align the outer buffer and keep QT at 1320x880.
        size = (1344, 880) if sample_pixels else (1320, 880)
        config.write_text("xwayland disable\nswaybg_command -\ndefault_border none\n"
                          f"output * mode {size[0]}x{size[1]}\n"
                          + ("gaps right 24\n" if sample_pixels else ""))
        env = dict(os.environ, XDG_RUNTIME_DIR=tmp, WLR_BACKENDS="x11",
                   WLR_RENDERER="pixman")
        for key in ["DISPLAY", "WAYLAND_DISPLAY", "WAYLAND_SOCKET", "SWAYSOCK", "I3SOCK"]:
            env.pop(key, None)
        # Only Sway sees Xvfb, which provides the virtual pointer and keyboard.
        with child(["sway", "-c", config], env=dict(env, DISPLAY=name)) as server:
            for _ in range(100):
                if server.poll() is not None:
                    raise RuntimeError("Headless compositor failed")
                displays = [p for p in root.glob("wayland-*") if p.is_socket()]
                ipc = list(root.glob(f"sway-ipc.*.{server.pid}.sock"))
                if len(displays) == len(ipc) == 1:
                    break
                time.sleep(0.1)
            else:
                raise RuntimeError("Private Wayland sockets unavailable")
            env.update(XDG_SESSION_TYPE="wayland", WAYLAND_DISPLAY=str(displays[0]), SWAYSOCK=str(ipc[0]))
            win = window(name, server, compositor=True, size=size)
            yield env, Wayland(env, server, Desktop(d, win), name)


@contextmanager
def input_method(env, xml, directory):
    """Compile a private test IME against the provided input-method-v2 protocol."""
    import select
    import socket

    code = directory / "ime.c"
    exe = directory / "ime"
    for mode, dest in [("client-header", directory / "ime.h"), ("private-code", code)]:
        sp.run(["wayland-scanner", mode, xml, dest], check=True)
    flags = sp.check_output(["pkg-config", "--cflags", "--libs", "wayland-client"],
                            text=True).split()
    sp.run(["cc", "-Wall", "-Werror", "-I", directory, Path(__file__).with_name("wayland-ime.c"),
            code, "-o", exe, *flags], check=True)
    with socket.socket(socket.AF_UNIX) as sock:
        sock.connect(env["WAYLAND_DISPLAY"])
        fd = sock.fileno()
        with child([exe, str(fd)], pass_fds=(fd,), stdin=sp.PIPE, stdout=sp.PIPE) as ime:
            def command(op=None):
                if op:
                    ime.stdin.write(op)
                    ime.stdin.flush()
                if not select.select([ime.stdout], [], [], 4)[0]:
                    raise RuntimeError("Private input method timed out")
                reply = ime.stdout.readline()
                if not reply.startswith(b"done " if op else b"ready"):
                    raise RuntimeError(f"Input method unavailable or inactive: {ime.poll()}")
            command()
            yield command
