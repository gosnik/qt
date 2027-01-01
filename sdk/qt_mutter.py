"""Private native Wayland seat with Mutter's accessibility keyboard service."""
from contextlib import contextmanager
import os
from pathlib import Path
import time

from gi.repository import Gio, GLib

from qt_xvfb import X, child

REMOTE = "org.gnome.Mutter.RemoteDesktop"


class Mutter:
    def __init__(self, server, desktop):
        self.server = server
        self.desktop = desktop
        self.bus = Gio.bus_get_sync(Gio.BusType.SESSION)
        dbus = "org.freedesktop.DBus"

        def query(method, name):
            return self.bus.call_sync(dbus, "/org/freedesktop/DBus", dbus, method,
                                      GLib.Variant("(s)", (name,)), None, 0, 3000, None).unpack()[0]

        self.owner = query("GetNameOwner", REMOTE)
        if (server.poll() is not None or query("GetConnectionUnixProcessID", self.owner) != server.pid
                or query("GetNameOwner", "org.freedesktop.a11y.Manager") != self.owner):
            raise RuntimeError("Private compositor or native keyboard service unavailable")
        self.path = self.bus.call_sync(self.owner, "/org/gnome/Mutter/RemoteDesktop", REMOTE,
                                       "CreateSession", None, None, 0, 3000, None).unpack()[0]
        self.call("Start")
        # Leave GNOME's initial Activities overview on the private seat.
        for down in (True, False):
            self.call("NotifyKeyboardKeysym", "(ub)", X.XStringToKeysym(b"Escape"), down)
        time.sleep(0.5)

    def call(self, method, signature=None, *args):
        if self.server.poll() is not None:
            raise RuntimeError("Isolated compositor stopped")
        params = GLib.Variant(signature, args) if signature else None
        self.bus.call_sync(self.owner, self.path, REMOTE + ".Session", method,
                           params, None, 0, 3000, None)

    def focused(self):
        from gi.repository import Atspi
        for i in range(self.desktop.get_child_count()):
            app = self.desktop.get_child_at_index(i)
            if app.get_process_id() == self.app.pid:
                for j in range(app.get_child_count()):
                    frame = app.get_child_at_index(j)
                    if frame.get_state_set().contains(Atspi.StateType.ACTIVE):
                        return frame
        return None

    def attach(self, app):
        self.app = app
        for _ in range(150):
            if app.poll() is not None:
                raise RuntimeError(f"QT exited with {app.returncode}")
            frame = self.focused()
            if frame:
                self.key("Escape", None)
                time.sleep(0.5)
                print("Native GNOME Wayland window:", frame.get_name(), app.pid, flush=True)
                return
            time.sleep(0.1)
        raise RuntimeError("Missing active QT window")

    def check(self):
        if self.app.poll() is not None or not self.focused():
            raise RuntimeError("Lost focus on isolated QT window")

    def key(self, symbol, modifier):
        self.check()

        def send(name, down):
            self.call("NotifyKeyboardKeysym", "(ub)", X.XStringToKeysym(name.encode()), down)
            # Exercise rapid document shortcuts, including modifier release.
            if symbol not in ("Home", "End", "a"):
                time.sleep(0.08)

        modifiers = (modifier,) if isinstance(modifier, str) else modifier or ()
        for name in modifiers:
            send(name, True)
        send(symbol, True)
        send(symbol, False)
        for name in reversed(modifiers):
            send(name, False)

    def open_editor(self, filename):
        from gi.repository import Atspi

        def find(label, role):
            for _ in range(50):
                self.check()
                frame = self.focused()
                for i in range(frame.get_child_count()):
                    node = frame.get_child_at_index(i)
                    if node.get_name().strip().endswith(label) and node.get_role_name() == role:
                        return node
                time.sleep(0.1)
            raise RuntimeError("Missing " + role + " " + label)

        # Activity selection follows the file type.
        node = find(filename, "toggle button")
        if not Atspi.Action.do_action(node, 0):
            raise RuntimeError("Cannot activate " + filename)
        find(filename, "entry")
        if filename.endswith(".md"):
            find("Manuscript", "button")
        if not Atspi.Component.grab_focus(find(filename, "entry")):
            raise RuntimeError("Cannot focus editor")
        for _ in range(50):
            if find(filename, "entry").get_state_set().contains(Atspi.StateType.FOCUSED):
                return
            time.sleep(0.1)
        raise RuntimeError("Editor did not acquire focus")


@contextmanager
def private_mutter(desktop):
    if os.environ.get("QT_PRIVATE_EDITOR_BUS") != "1" or "DISPLAY" in os.environ or "WAYLAND_DISPLAY" in os.environ:
        raise RuntimeError("Mutter needs a private display-free bus")
    env = dict(os.environ, XDG_SESSION_TYPE="wayland", XDG_CURRENT_DESKTOP="GNOME",
               LIBGL_ALWAYS_SOFTWARE="1")
    socket = Path(env["XDG_RUNTIME_DIR"]) / "qt-test"
    with child(["gnome-shell", "--wayland", "--headless", "--no-x11",
                "--virtual-monitor", "1320x944", "--wayland-display", socket.name], env=env) as server:
        for _ in range(100):
            if server.poll() is not None:
                raise RuntimeError("Headless GNOME Shell exited")
            if socket.is_socket():
                break
            time.sleep(0.1)
        else:
            raise RuntimeError("No private Wayland socket")
        time.sleep(3)
        seat = Mutter(server, desktop)
        try:
            yield dict(env, WAYLAND_DISPLAY=socket.name), seat
        finally:
            seat.call("Stop")
