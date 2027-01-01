#!/usr/bin/env python3
"""Verify desktop slash endpoints using a private display and a fake gh executable."""
import argparse
import json
import os
from pathlib import Path
import subprocess
import tempfile
import time

from qt_xvfb import Desktop, X, child, fingerprint, private_display, window


def check_themes(binary, out):
    import csv
    import io
    import string
    import threading
    from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

    class Provider(BaseHTTPRequestHandler):
        posts = 0

        def do_GET(self):
            self.send_error(404)

        def do_POST(self):
            type(self).posts += 1
            self.send_error(500)

    out.mkdir(parents=True, exist_ok=True)
    with (tempfile.TemporaryDirectory(prefix="qt-themes-") as tmp,
          private_display(60) as (display, d),
          ThreadingHTTPServer(("127.0.0.1", 0), Provider) as server):
        threading.Thread(target=server.serve_forever, daemon=True).start()
        root = Path(tmp)
        home, project = root / "agent", root / "project-first"
        home.mkdir()
        project.mkdir()
        (home / "models.json").write_text(json.dumps({"providers": {"openrouter": {
            "apiKey": "fixture", "baseUrl": f"http://127.0.0.1:{server.server_port}"}}}))
        (home / "settings.json").write_text(json.dumps({"defaultProvider": "openrouter", "defaultModel": "test/model"}))
        env = dict(os.environ, HOME=tmp, QT_CODING_AGENT_DIR=str(home), XDG_RUNTIME_DIR=tmp,
                   DISPLAY=display, WGPU_BACKEND="vulkan", PI_OFFLINE="1")
        env.pop("WAYLAND_DISPLAY", None)
        with child([binary, "--cwd", project, "--no-extensions"], env=env, cwd=project) as app:
            ui = Desktop(d, window(display, app))
            X.XResizeWindow(d, ui.win, 1320, 990)
            X.XFlush(d)
            time.sleep(1)
            ui.click(1036, 105)

            def shot(label):
                time.sleep(0.7)
                path = out / (label + ".png")
                subprocess.run(["import", "-display", display, "-window", hex(ui.win), path], check=True)
                return path

            def locate(path, label):
                rows = list(csv.DictReader(io.StringIO(subprocess.check_output(
                    ["tesseract", path, "stdout", "tsv"], stderr=subprocess.DEVNULL, text=True)), delimiter="\t"))
                words = label.lower().split()
                for i in range(len(rows) - len(words) + 1):
                    r = rows[i:i + len(words)]
                    if [x["text"].lower().strip(string.punctuation + "‘’“”") for x in r] == words:
                        return int(r[0]["left"]) + int(r[0]["width"]) // 2, int(r[0]["top"]) + int(r[0]["height"]) // 2
                raise AssertionError(f"{label!r} missing in {path}")

            def command(text):
                ui.click(1100, 850)
                ui.key("a", "Control_L")
                for c in text:
                    ui.key({"/": "slash", " ": "space"}.get(c, c))
                    time.sleep(.04)
                ui.key("Return")

            command("/settings theme")
            page = shot("theme-settings")
            locate(page, "Appearance theme")
            x, y = locate(page, "Desktop palette")
            ui.click(x, y)
            options = shot("theme-options")
            x, y = locate(options, "light")
            ui.click(x, y)
            selected = shot("theme-light")
            locate(selected, "Appearance theme")
            locate(selected, "light")
            assert json.loads((home / "settings.json").read_text())["theme"] == "light"
            command("/settings themes")
            page = shot("themes-settings")
            locate(page, "Appearance theme")
            x, y = locate(page, "light")
            ui.click(x, y)
            options = shot("themes-options")
            x, y = locate(options, "dark")
            ui.click(x, y)
            selected = shot("themes-dark")
            locate(selected, "Appearance theme")
            locate(selected, "dark")
            assert json.loads((home / "settings.json").read_text())["theme"] == "dark"
            assert Provider.posts == 0
            (out / "result.json").write_text(json.dumps({"binary_sha256": fingerprint(binary),
                "theme": "light", "themes": "dark", "provider_posts": 0}, indent=2))
    print("PASS: both theme settings routes and persisted selections")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--themes-only", action="store_true")
    args = parser.parse_args()
    out = args.output.resolve()
    out.mkdir(parents=True, exist_ok=True)
    if args.themes_only:
        check_themes(args.binary.resolve(strict=True), out)
        return
    with tempfile.TemporaryDirectory(prefix="qt-slash-") as tmp, private_display(60) as (display, d):
        root = Path(tmp)
        home, project, bindir = (root / x for x in ("agent", "project-first", "bin"))
        for p in (home, project, bindir):
            p.mkdir()
        changelog = project / "reference/pi/packages/coding-agent/CHANGELOG.md"
        changelog.parent.mkdir(parents=True)
        changelog.write_text("# Changelog\n\n## 9.8.7\n- Fixture release marker\n\n## 9.8.6\n- Older entry\n")
        (home / "models.json").write_text(json.dumps({"providers": {"openrouter": {
            "apiKey": "fixture", "baseUrl": "http://127.0.0.1:9"}}}))
        (home / "settings.json").write_text(json.dumps({"defaultProvider": "openrouter", "defaultModel": "test/model"}))
        session = root / "session.jsonl"
        rows = [
            {"type": "session", "version": 3, "id": "fixture", "timestamp": "2026-01-01T00:00:00Z", "cwd": str(project)},
            {"type": "message", "id": "u", "parentId": None, "timestamp": "2026-01-01T00:00:01Z",
             "message": {"role": "user", "content": "Fixture question"}},
            {"type": "message", "id": "a", "parentId": "u", "timestamp": "2026-01-01T00:00:02Z",
             "message": {"role": "assistant", "content": [{"type": "text", "text": "Private fixture answer"}],
                         "provider": "fixture", "model": "test", "usage": {}, "stopReason": "stop"}},
        ]
        session.write_text("".join(json.dumps(row) + "\n" for row in rows))
        # Never resolve a real gh. Capture the would-be upload locally.
        gh = bindir / "gh"
        gh.write_text("""#!/bin/sh
printf '%s\\n' "$*" >> "$QT_FAKE_GH_DIR/commands.txt"
if [ "$1" = auth ] && [ "$2" = status ]; then exit 0; fi
if [ "$1" = gist ] && [ "$2" = create ] && [ "$3" = --public=false ]; then
    cp "$4" "$QT_FAKE_GH_DIR/export.html" || exit 1
    echo https://gist.github.com/fixture/deadbeef
    exit 0
fi
exit 1
""")
        gh.chmod(0o700)
        env = dict(HOME=tmp, PATH=str(bindir) + ":" + os.environ["PATH"], DISPLAY=display,
                   QT_CODING_AGENT_DIR=str(home), QT_FAKE_GH_DIR=str(root),
                   XDG_RUNTIME_DIR=tmp, WGPU_BACKEND="vulkan", PI_OFFLINE="1")
        with child([args.binary.resolve(strict=True), "--cwd", project, "--no-extensions",
                    "--session", session], env=env, cwd=project) as app:
            ui = Desktop(d, window(display, app))
            X.XResizeWindow(d, ui.win, 1320, 990)
            X.XFlush(d)
            time.sleep(1)
            ui.click(1036, 105)
            time.sleep(.6)
            def shot(label):
                time.sleep(.8)
                path = out / (label + ".png")
                subprocess.run(["import", "-display", display, "-window", hex(ui.win), path], check=True)
                return subprocess.check_output(["tesseract", path, "stdout"], stderr=subprocess.DEVNULL, text=True).lower()
            def command(text):
                ui.click(1100, 850)
                ui.key("a", "Control_L")
                for c in text:
                    ui.key({"/": "slash", "-": "minus", " ": "space"}.get(c, c))
                    time.sleep(.04)
                ui.key("Return")
            observations = {}
            for name, expected in (("session", "fixture"), ("status", "model"),
                                   ("changelog", "9.8.7"), ("copy", "copied")):
                command("/" + name)
                text = shot(name)
                if name == "changelog":
                    region = subprocess.check_output(["convert", out / "changelog.png",
                        "-crop", "375x370+940+120", "-resize", "230%", "png:-"])
                    text = subprocess.check_output(["tesseract", "stdin", "stdout", "--psm", "6"],
                        input=region, stderr=subprocess.DEVNULL).decode().lower()
                    assert all(s in text for s in ("session", "status", "changelog", "clear results")), text
                assert expected in text, (name, text)
                observations[name] = True
                if name == "changelog":
                    ui.click(950, 404)
                    expanded = shot("changelog-expanded")
                    assert "release marker" in expanded and "older entry" not in expanded, expanded
                if name == "copy":
                    code = "import tkinter as t; r=t.Tk(); r.withdraw(); print(r.clipboard_get(),end='')"
                    value = subprocess.check_output(["/usr/bin/python3", "-c", code], env=env, timeout=5).decode()
                    assert value == "Private fixture answer", value
            command("/share")
            text = shot("share-fake")
            assert "share url" in text or "deadbeef" in text, text
            calls = (root / "commands.txt").read_text().splitlines()
            assert calls[0] == "auth status" and calls[1].startswith("gist create --public=false "), calls
            assert "Private fixture answer" in (root / "export.html").read_text()
            assert len(calls) == 2
            observations["share"] = "fake gh only, private flag, full session HTML captured locally"
            (out / "result.json").write_text(json.dumps({"binary_sha256": fingerprint(args.binary), **observations}, indent=2))
    print("PASS: session, status, changelog, copy and simulated private share")


if __name__ == "__main__":
    main()
