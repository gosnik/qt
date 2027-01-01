#!/usr/bin/env python3
"""Private Wayland live-scale round trip for the read-only draft preview."""
import argparse
import json
import os
from pathlib import Path
import re
import subprocess as sp
import tempfile
import time

from PIL import Image, ImageChops
from qt_wayland import private_wayland
from qt_xvfb import X, XT, child, fingerprint

FIXTURE = Path("crates/qt-novel/tests/fixtures/outline-breakwater.md")
PACKAGE = Path("examples/workbenches/novelist").resolve()

# Read the private compositor's clipboard using its data-control protocol.
# No host clipboard or external process outside the private Wayland session is used.
CLIPBOARD = r"""
#include <wayland-client.h>
#include "control.h"
#include <stdint.h>
#include <stdio.h>
#include <string.h>
#include <unistd.h>
static struct wl_seat *seat;
static struct zwlr_data_control_manager_v1 *manager;
static struct zwlr_data_control_offer_v1 *selected;
static const char *plain;
static void global(void *p, struct wl_registry *r, uint32_t id, const char *name, uint32_t v) {
    (void)p; (void)v;
    if (!strcmp(name, "wl_seat")) seat = wl_registry_bind(r, id, &wl_seat_interface, 1);
    if (!strcmp(name, "zwlr_data_control_manager_v1"))
        manager = wl_registry_bind(r, id, &zwlr_data_control_manager_v1_interface, 1);
}
static void removed(void *p, struct wl_registry *r, uint32_t id) {(void)p;(void)r;(void)id;}
static void mime(void *p, struct zwlr_data_control_offer_v1 *o, const char *type) {
    (void)p;(void)o;
    if (!strcmp(type, "text/plain;charset=utf-8")) plain = "text/plain;charset=utf-8";
    else if (!strcmp(type, "text/plain") && !plain) plain = "text/plain";
}
static const struct zwlr_data_control_offer_v1_listener offer_listener = { .offer = mime };
static void offer(void *p, struct zwlr_data_control_device_v1 *d, struct zwlr_data_control_offer_v1 *o) {
    (void)p;(void)d; plain = 0; zwlr_data_control_offer_v1_add_listener(o, &offer_listener, NULL);
}
static void selection(void *p, struct zwlr_data_control_device_v1 *d, struct zwlr_data_control_offer_v1 *o) {
    (void)p;(void)d; if (o && plain) selected = o;
}
static void finished(void *p, struct zwlr_data_control_device_v1 *d) {(void)p;(void)d;}
static void primary(void *p, struct zwlr_data_control_device_v1 *d, struct zwlr_data_control_offer_v1 *o) {
    (void)p;(void)d;(void)o;
}
int main(int argc, char **argv) {
    (void)argv;
    struct wl_display *display = wl_display_connect(NULL);
    if (!display) return 2;
    struct wl_registry *registry = wl_display_get_registry(display);
    const struct wl_registry_listener reg = { .global = global, .global_remove = removed };
    wl_registry_add_listener(registry, &reg, NULL);
    if (wl_display_roundtrip(display) < 0 || !seat || !manager) return 3;
    struct zwlr_data_control_device_v1 *device =
        zwlr_data_control_manager_v1_get_data_device(manager, seat);
    const struct zwlr_data_control_device_v1_listener listener = {
        .data_offer = offer, .selection = selection, .finished = finished, .primary_selection = primary
    };
    zwlr_data_control_device_v1_add_listener(device, &listener, NULL);
    if (wl_display_roundtrip(display) < 0) return 4;
    if (argc > 1) {
        zwlr_data_control_device_v1_set_selection(device, NULL);
        return wl_display_roundtrip(display) < 0 ? 9 : 0;
    }
    if (!selected) return 4;
    int fds[2]; if (pipe(fds)) return 5;
    zwlr_data_control_offer_v1_receive(selected, plain, fds[1]);
    if (wl_display_flush(display) < 0) return 6;
    close(fds[1]);
    char buf[4096]; ssize_t n;
    while ((n = read(fds[0], buf, sizeof buf)) > 0)
        if (fwrite(buf, 1, (size_t)n, stdout) != (size_t)n) return 7;
    return n < 0 ? 8 : 0;
}
"""


def clipboard_reader(directory, env):
    xml = Path("/usr/share/qt6/wayland/protocols/wlr-data-control/wlr-data-control-unstable-v1.xml")
    if not xml.is_file():
        xml = Path("/usr/share/wlr-protocols/unstable/wlr-data-control-unstable-v1.xml")
    header, code, source, binary = [directory / name for name in
                                     ("control.h", "control.c", "clipboard.c", "clipboard")]
    sp.run(["wayland-scanner", "client-header", xml, header], check=True)
    sp.run(["wayland-scanner", "private-code", xml, code], check=True)
    source.write_text(CLIPBOARD)
    flags = sp.check_output(["pkg-config", "--cflags", "--libs", "wayland-client"], text=True).split()
    sp.run(["cc", source, code, "-o", binary, *flags], check=True)
    def clipboard(clear=False):
        return sp.check_output([binary, *(["--clear"] if clear else [])], env=env, timeout=5)
    return clipboard


def main(binary, cli, output):
    output.mkdir(parents=True, exist_ok=True)
    original = FIXTURE.read_bytes()
    with tempfile.TemporaryDirectory() as tmp, private_wayland() as (wayland, desktop):
        home = Path(tmp)
        root = home / "project-first"
        root.mkdir()
        draft = root / "Breakwater.md"
        draft.write_bytes(original)
        agent = home / "agent"
        agent.mkdir()
        (agent / "projects.json").write_text(json.dumps({"projects": [{"path": str(root)}]}))
        env = {key: wayland[key] for key in (
            "PATH", "XDG_RUNTIME_DIR", "WAYLAND_DISPLAY", "SWAYSOCK", "XDG_SESSION_TYPE"
        )}
        env.update(HOME=tmp, QT_CODING_AGENT_DIR=str(agent),
                   WGPU_BACKEND="vulkan", WGPU_FORCE_FALLBACK_ADAPTER="1",
                   QT_PREVIEW_TIMINGS="1", QT_PREVIEW_BACKEND="vello")
        clipboard = clipboard_reader(home, env)

        def command(*args):
            return sp.check_output(args, env=env, cwd=root, text=True)

        def workbench(*args):
            return command(cli, "workbench", *args).strip()

        package = home / "novelist.wspkg"
        pin = workbench("pack", PACKAGE, package)
        workbench("install", package, pin)
        workbench("enable", pin)
        workbench("activate", pin, "graph.story.read", "layout.compose", "manuscript.ui")

        def sway(*args):
            return json.loads(command("swaymsg", "-r", *args))

        def action(*args):
            result = sway(*args)
            if not isinstance(result, list) or not all(r.get("success") for r in result):
                raise RuntimeError(f"Sway command failed: {result}")

        def scale():
            outputs = [o for o in sway("-t", "get_outputs") if o.get("active")]
            if len(outputs) != 1:
                raise RuntimeError("Expected one private output")
            return outputs[0]["scale"]

        def set_scale(value):
            action("output", "*", "scale", str(value))
            deadline = time.monotonic() + 8
            while time.monotonic() < deadline:
                if scale() == value:
                    time.sleep(1)
                    return
                time.sleep(.1)
            raise RuntimeError(f"Private output did not reach scale {value}")

        def click(x, y):
            desktop.check()
            # Input goes through the private outer Xvfb seat so Winit receives
            # real pointer/keyboard serials for focus and clipboard operations.
            info = sp.check_output(["xwininfo", "-display", desktop.outer_display,
                                    "-id", hex(desktop.xdisplay.win)], text=True)
            left = int(re.search(r"Absolute upper-left X:\s*(-?\d+)", info)[1])
            top = int(re.search(r"Absolute upper-left Y:\s*(-?\d+)", info)[1])
            desktop.xdisplay.click(left + x, top + y)
            time.sleep(.35)

        def key(symbol, modifier=None):
            desktop.check()
            d = desktop.xdisplay.d
            def send(name, down):
                code = X.XKeysymToKeycode(d, X.XStringToKeysym(name.encode()))
                XT.XTestFakeKeyEvent(d, code, down, 0)
                X.XFlush(d)
                time.sleep(.08)
            if modifier:
                send(modifier, 1)
            send(symbol, 1)
            send(symbol, 0)
            if modifier:
                send(modifier, 0)
            time.sleep(.3)

        log = output / "app.log"
        with log.open("w") as stderr, child(
            [binary, "--cwd", root, "--no-extensions"], env=env, cwd=root, stderr=stderr
        ) as app:
            desktop.attach(app)

            def trace():
                return log.read_text(errors="replace").splitlines()

            def wait_for(predicate, description, timeout=15):
                deadline = time.monotonic() + timeout
                while time.monotonic() < deadline:
                    desktop.check()
                    lines = trace()
                    if predicate(lines):
                        return lines
                    time.sleep(.15)
                raise RuntimeError(f"Timed out: {description}; last trace {trace()[-12:]}")

            def count(lines, marker):
                return sum(line.startswith(marker) for line in lines)

            def observed(lines, value):
                import math
                previews = [(i, line) for i, line in enumerate(lines)
                            if line.startswith("qt-preview egui ")]
                presents = [(i, line) for i, line in enumerate(lines)
                            if line.startswith("qt-vello-present ")]
                if not previews or not presents:
                    return False
                pi, preview = previews[-1]
                vi, present = presents[-1]
                p = dict(part.split("=", 1) for part in preview.split()[2:])
                v = dict(part.split("=", 1) for part in present.split()[1:])
                if float(p["scale"]) != value or vi <= pi:
                    return False
                # At 2× the responsive dock fills the workspace, while at
                # 1× it returns to the right-hand column.
                if not (float(p["x"]) < 100 if value == 2 else float(p["x"]) > 900):
                    return False
                # The preview clips to the text edit and its parent, so the
                # target may be shorter than the scroll area's inner rect.
                width = math.ceil(float(p["width"]) * value)
                height = math.ceil(float(p["height"]) * value)
                return (abs(int(v["width"]) - width) <= 8 * value
                        and 100 * value < int(v["height"]) <= height + 2)

            def shot(label):
                path = output / f"{label}.png"
                sp.run(["grim", str(path)], env=env, check=True)
                return path

            def copy_selection():
                key("c", "Control_L")
                deadline = time.monotonic() + 4
                while time.monotonic() < deadline:
                    try:
                        if clipboard() == original:
                            return
                    except sp.CalledProcessError:
                        pass
                    time.sleep(.1)
                raise RuntimeError("Private clipboard did not contain the exact selected draft")

            time.sleep(1.5)
            click(74, 270)
            time.sleep(.7)
            click(350, 815)
            shot("menu")
            click(400, 788)
            click(830, 105)
            wait_for(lambda ls: observed(ls, 1) and count(ls, "qt-vello-present") > 0,
                     "initial scale-1 Vello presentation")
            time.sleep(1)
            initial = shot("initial")
            # Select the reference's full text without editing the source.
            click(1090, 280)
            key("a", "Control_L")
            copy_selection()
            time.sleep(.5)
            selected = shot("selected-before")
            before = trace()
            releases = count(before, "qt-vello-release")
            presents = count(before, "qt-vello-present")

            set_scale(2)
            wait_for(lambda ls: observed(ls, 2) and count(ls, "qt-vello-release") > releases
                     and count(ls, "qt-vello-present") > presents,
                     "scale-2 layout, release and presentation")
            clipboard(clear=True)
            copy_selection()
            shot("scale-2")
            middle = trace()
            set_scale(1)
            wait_for(lambda ls: observed(ls, 1)
                     and count(ls, "qt-vello-release") > count(middle, "qt-vello-release")
                     and count(ls, "qt-vello-present") > count(middle, "qt-vello-present"),
                     "restored scale-1 layout, release and presentation")
            returned = shot("selected-after")
            clipboard(clear=True)
            copy_selection()
            assert draft.read_bytes() == original == FIXTURE.read_bytes(), "Source changed"
            assert not (root / "novel.json").exists()
            # Compare the visible reference text region, excluding toolbar and cursor.
            box = (1000, 160, 1300, 700)
            def changed_pixels(first, second):
                with Image.open(first) as a, Image.open(second) as b:
                    assert a.size == b.size, (a.size, b.size)
                    diff = ImageChops.difference(a.convert("RGB").crop(box), b.convert("RGB").crop(box))
                    pixels = diff.tobytes()
                    return sum(max(r, g, b) > 32
                               for r, g, b in zip(pixels[::3], pixels[1::3], pixels[2::3]))
            selection_pixels = changed_pixels(initial, selected)
            assert selection_pixels > 1000, "No visible reference selection"
            changed = changed_pixels(selected, returned)
            assert changed < 3000, f"Reference selection changed: {changed} pixels"
            lines = trace()
            assert not count(lines, "qt-vello-fallback"), "Unexpected Vello fallback"
            result = dict(binary=fingerprint(binary), fixture=fingerprint(FIXTURE),
                          scales=[1, 2, 1], releases=count(lines, "qt-vello-release"),
                          presentations=count(lines, "qt-vello-present"),
                          selection_pixels=selection_pixels, reference_changed_pixels=changed,
                          source_unchanged=True)
            (output / "observations.json").write_text(json.dumps(result, indent=2) + "\n")
            print("PASS private Wayland 1→2→1:", json.dumps(result), flush=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("cli", type=Path)
    parser.add_argument("output", type=Path)
    args = parser.parse_args()
    main(args.binary.resolve(strict=True), args.cli.resolve(strict=True), args.output.resolve())
