"""Shared isolated X11 harness. Never opens the session display."""

import ctypes as C
import hashlib
import platform
import re
import subprocess as sp
import time
from contextlib import contextmanager

X = C.CDLL("libX11.so.6")
XT = C.CDLL("libXtst.so.6")
X.XOpenDisplay.restype = C.c_void_p
X.XGetImage.restype = C.c_void_p
X.XDestroyImage.argtypes = [C.c_void_p]


# Interior of the Markdown button shared by the 1320 × 880 Compose and
# default manuscript fixtures. Show page occupies a different position.
MARKDOWN_BUTTON = (560, 152)


# Render-world requests, before surface capability fallback or driver clamping.
PRESENT = {
    "fifo": "Fifo None",
    "fifo-one": "Fifo Some(1)",
    "mailbox": "Mailbox None",
    "auto": "AutoNoVsync None",
}


def fingerprint(path):
    digest = hashlib.sha256()
    with path.open("rb") as source:
        for chunk in iter(lambda: source.read(1024 * 1024), b""):
            digest.update(chunk)
    return digest.hexdigest()


def trace_environment(binary):
    # Identify the artifact without capturing the local path or host name.
    return dict(binary_sha256=fingerprint(binary), kernel=platform.release(),
                architecture=platform.machine(), backend="vulkan")


def check_window_samples(log, samples):
    if samples is not None:
        expected = f"qt-window-samples {samples}"
        if expected not in log.read_text(errors="replace").splitlines():
            raise RuntimeError(f"Missing extracted camera confirmation: {expected}")


def check_presentation(log, present):
    if present:
        request = f"qt-present-request {PRESENT[present]}"
        if request not in log.read_text(errors="replace").splitlines():
            raise RuntimeError(f"Missing render-world confirmation: {request}")


class XImage(C.Structure):
    _fields_ = [
        ("width", C.c_int),
        ("height", C.c_int),
        ("xoffset", C.c_int),
        ("format", C.c_int),
        ("data", C.c_void_p),
        ("byte_order", C.c_int),
        ("bitmap_unit", C.c_int),
        ("bitmap_bit_order", C.c_int),
        ("bitmap_pad", C.c_int),
        ("depth", C.c_int),
        ("stride", C.c_int),
        ("bits", C.c_int),
    ]


class Desktop:
    def __init__(self, d, win):
        self.d, self.win = d, win
        X.XSetInputFocus(d, win, 2, 0)
        X.XFlush(d)

    def click(self, x, y):
        XT.XTestFakeMotionEvent(self.d, -1, x, y, 0)
        X.XFlush(self.d)
        time.sleep(0.06)
        for down in [1, 0]:
            XT.XTestFakeButtonEvent(self.d, 1, down, 0)
            X.XFlush(self.d)
            time.sleep(0.04)

    def key(self, key, modifier=None):
        codes = [
            X.XKeysymToKeycode(self.d, X.XStringToKeysym(k.encode()))
            for k in [modifier, key]
            if k
        ]
        start = time.monotonic()
        for code in codes:
            XT.XTestFakeKeyEvent(self.d, code, 1, 0)
        for code in reversed(codes):
            XT.XTestFakeKeyEvent(self.d, code, 0, 0)
        X.XFlush(self.d)
        return start

    def pixels(self, x, y, w, h):
        image = X.XGetImage(self.d, self.win, x, y, w, h, C.c_ulong(-1), 2)
        if not image:
            raise RuntimeError("Window capture failed")
        try:
            src = C.cast(image, C.POINTER(XImage)).contents
            return C.string_at(src.data, h * src.stride)
        finally:
            X.XDestroyImage(image)


@contextmanager
def child(argv, **kwargs):
    process = sp.Popen(argv, **kwargs)
    try:
        yield process
    finally:
        if process.poll() is None:
            process.terminate()
            try:
                process.wait(timeout=5)
            except sp.TimeoutExpired:
                process.kill()
                process.wait()


@contextmanager
def private_display(hz, *, scale=1):
    # Only the display number returned by our own server is ever used.
    with child(
        [
            "Xvfb",
            "-displayfd",
            "1",
            "-nolisten",
            "tcp",
            "-screen",
            "0",
            f"{1600 * scale}x{1000 * scale}x24",
            "-fakescreenfps",
            str(hz),
        ],
        stdout=sp.PIPE,
    ) as server:
        name = ":" + str(int(server.stdout.readline()))
        d = C.c_void_p(X.XOpenDisplay(name.encode()))
        if not d.value or server.poll() is not None:
            raise RuntimeError("Could not open private Xvfb")
        try:
            yield name, d
        finally:
            X.XCloseDisplay(d)


def window(display, app, *, compositor=False, scale=1, size=(1320, 880)):
    width, height = size
    title = r".*" if compositor else r'"qt — project-first"'
    for _ in range(160):
        if app.poll() is not None:
            raise RuntimeError(f"{app.args[0]} exited with {app.returncode}")
        tree = sp.check_output(
            ["xwininfo", "-display", display, "-root", "-tree"], text=True
        )
        match = re.search(rf'(0x[0-9a-f]+) {title}.*{width * scale}x{height * scale}\+0\+0', tree)
        if match:
            # X11 publishes the title before mapping the window. Focusing
            # it before IsViewable can terminate the probe with BadMatch.
            info = sp.run(
                ["xwininfo", "-display", display, "-id", match[1], "-stats"],
                capture_output=True, text=True,
            )
            if "Map State: IsViewable" in info.stdout:
                return int(match[1], 16)
        time.sleep(0.1)
    raise RuntimeError(f"Expected a {width} × {height} window at {scale}× scale")
