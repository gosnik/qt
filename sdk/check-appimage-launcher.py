#!/usr/bin/env python3
"""Verify AppImage launcher registration on a private X11 display and home."""

import argparse
import csv
import io
import json
import os
from pathlib import Path
import re
import subprocess as sp
import tempfile
import time

from qt_xvfb import Desktop, X, child, fingerprint, private_display, window


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("image", type=Path)
    parser.add_argument("output", type=Path)
    args = parser.parse_args()
    image, output = args.image.resolve(), args.output.resolve()
    output.mkdir(parents=True, exist_ok=True)
    assert image.is_file() and image.suffix == ".AppImage"

    with tempfile.TemporaryDirectory(prefix="qt-appimage-") as tmp, private_display(60) as (display, d):
        root = Path(tmp)
        home, data, project = (root / name for name in ("home", "data", "project-first"))
        for p in (home, data, project, root / "runtime", root / "cache", root / "config"):
            p.mkdir(mode=0o700)
        (project / "draft.md").write_text("Private launcher verification.\n")
        # No inherited desktop session, agent home, provider credentials or D-Bus.
        env = {
            "PATH": os.environ["PATH"], "HOME": str(home), "DISPLAY": display,
            "XDG_DATA_HOME": str(data), "XDG_CONFIG_HOME": str(root / "config"),
            "XDG_CACHE_HOME": str(root / "cache"), "XDG_RUNTIME_DIR": str(root / "runtime"),
            "QT_CODING_AGENT_DIR": str(root / "agent"), "APPIMAGE_EXTRACT_AND_RUN": "1",
            "WGPU_BACKEND": "vulkan", "HTTP_PROXY": "http://127.0.0.1:9",
            "HTTPS_PROXY": "http://127.0.0.1:9", "ALL_PROXY": "http://127.0.0.1:9",
            "NO_PROXY": "127.0.0.1,localhost",
        }
        desktop = data / "applications/qt.desktop"

        def shot(ui, name):
            time.sleep(0.6)
            path = output / (name + ".png")
            sp.run(["import", "-display", display, "-window", hex(ui.win), path], check=True)
            return path

        def locate(ui, label):
            path = shot(ui, "current")
            rows = list(csv.DictReader(io.StringIO(sp.check_output(
                ["tesseract", path, "stdout", "tsv"], text=True, stderr=sp.DEVNULL
            )), delimiter="\t"))
            normalize = lambda word: "".join(c for c in word.lower() if c.isalnum())
            words = [normalize(word) for word in label.split()]
            for i in range(len(rows) - len(words) + 1):
                part = rows[i:i + len(words)]
                if [normalize(r["text"]) for r in part] == words:
                    return (int(part[0]["left"]) + int(part[0]["width"]) // 2,
                            int(part[0]["top"]) + int(part[0]["height"]) // 2)
            raise AssertionError(f"Missing {label}; see {path}")

        def process_info(ui, name):
            prop = sp.check_output(["xprop", "-display", display, "-id", hex(ui.win), "_NET_WM_PID"], text=True)
            match = re.search(r"=\s*(\d+)", prop)
            assert match, prop
            pid = int(match[1])
            environment = Path(f"/proc/{pid}/environ").read_bytes().split(b"\0")
            wanted = {b"OWD", b"APPDIR", b"APPIMAGE", b"PWD"}
            fields = {}
            for entry in environment:
                key, sep, value = entry.partition(b"=")
                if sep and key in wanted:
                    fields[key.decode()] = os.fsdecode(value)
            fields["cwd"] = os.readlink(f"/proc/{pid}/cwd")
            (output / f"{name}-process.json").write_text(json.dumps(fields, indent=2) + "\n")
            return fields

        def mapped_window():
            for _ in range(300):
                tree = sp.check_output(["xwininfo", "-display", display, "-root", "-tree"], text=True)
                for line in tree.splitlines():
                    match = re.search(r'(0x[0-9a-f]+) "qt(?: — [^"]*)?".*1320x880', line)
                    if match:
                        info = sp.check_output(["xwininfo", "-display", display, "-id", match[1], "-stats"], text=True)
                        if "Map State: IsViewable" in info:
                            return int(match[1], 16)
                time.sleep(0.1)
            raise RuntimeError("GIO did not open a visible qt window")

        with (output / "app.log").open("w") as log:
            with child([image, "--no-extensions"], env=env,
                       cwd=project, stdout=log, stderr=sp.STDOUT) as app:
                ui = Desktop(d, window(display, app))
                direct = process_info(ui, "direct")
                assert Path(direct["cwd"]) == project, direct
                # The layout menu exposes Services, including launcher registration.
                ui.click(1260, 23)
                time.sleep(0.4)
                shot(ui, "menu")
                # Select the Show panel submenu, then Services.
                ui.click(*locate(ui, "Show panel"))
                time.sleep(0.4)
                ui.click(*locate(ui, "Services"))
                time.sleep(0.5)
                shot(ui, "services")
                for number in (1, 2):
                    previous = desktop.stat().st_ino if desktop.exists() else None
                    ui.click(*locate(ui, "Add to Applications Menu"))
                    for _ in range(100):
                        if desktop.exists() and desktop.stat().st_ino != previous:
                            break
                        time.sleep(0.1)
                    assert desktop.is_file() and desktop.stat().st_ino != previous, "Launcher was not replaced"
                    time.sleep(0.7)
                    sp.run(["desktop-file-validate", desktop], check=True)
                    contents = desktop.read_text()
                    assert str(image) in contents, contents
                    assert str(home) in contents, contents
                    icon_sources = Path(__file__).resolve().parents[1] / "packaging/icons"
                    for icon, source in (
                        (data / "icons/hicolor/scalable/apps/qt.svg", icon_sources / "qt.svg"),
                        (data / "icons/hicolor/128x128/apps/qt.png", icon_sources / "png/qt-128.png"),
                    ):
                        assert icon.read_bytes() == source.read_bytes(), f"Icon differs: {icon}"
                    if number == 2:
                        assert contents == (output / "launcher-1.desktop").read_text()
                    (output / f"launcher-{number}.desktop").write_text(contents)
                    shot(ui, f"registered-{number}")
                # AppImage extract-and-run can leave the GUI child alive when
                # its wrapper exits. Close its X client so GIO cannot match it.
                original = ui.win
                X.XKillClient(d, original)
                X.XFlush(d)
                for _ in range(100):
                    info = sp.run(["xwininfo", "-display", display, "-id", hex(original)], capture_output=True)
                    if info.returncode:
                        break
                    time.sleep(.1)
                else:
                    raise RuntimeError("Original desktop window did not close")
        # GIO uses the same disposable environment and the generated desktop file.
        with (output / "gio.log").open("w") as log:
            sp.run(["gio", "launch", desktop], env=env, cwd=project, stdout=log,
                   stderr=sp.STDOUT, check=True)
            win = mapped_window()
            ui = Desktop(d, win)
            launch = process_info(ui, "gio")
            assert Path(launch["cwd"]) == home, launch
            for _ in range(60):
                path = shot(ui, "gio-window")
                text = sp.check_output(["tesseract", path, "stdout", "--psm", "11"], text=True, stderr=sp.DEVNULL).lower()
                if "search or command" in text:
                    break
            else:
                raise AssertionError("GIO window never painted the desktop; see gio-window.png")
            info = sp.check_output(["xwininfo", "-display", display, "-id", hex(win)], text=True)
            assert '"qt — home"' in info, f"Expected the registered home as project, got {info}"
            ui.key("k", "Control_L")
            time.sleep(.5)
            path = shot(ui, "gio-command")
            text = sp.check_output(["tesseract", path, "stdout", "--psm", "11"], text=True, stderr=sp.DEVNULL).lower()
            assert "search" in text and ("command" in text or "project" in text), text
            X.XKillClient(d, win)
            X.XFlush(d)
        report = {"image_sha256": fingerprint(image), "registration_count": 2,
                  "desktop_valid": True, "icons": True, "gio_window": True,
                  "gio_rendered": True, "gio_command_palette": True}
        (output / "report.json").write_text(json.dumps(report, indent=2) + "\n")
    print("PASS private AppImage launcher registration and GIO launch")


if __name__ == "__main__":
    main()
