#!/usr/bin/env python3
"""Smoke-test a staged Flatpak runtime with an isolated X11 editor."""
import argparse
import os
from pathlib import Path
import subprocess as sp
import sys
import tempfile
import time
from qt_xvfb import Desktop, child, fingerprint, private_display, window

p = argparse.ArgumentParser(description=__doc__)
p.add_argument("staging", type=Path)
p.add_argument("output", type=Path)
p.add_argument("--bundle", action="store_true", help="Install a bundle only into a disposable user Flatpak directory")
a = p.parse_args()
if a.bundle and os.environ.get("QT_FLATPAK_PRIVATE_BUS") != "1":
    before = sp.check_output(["flatpak", "--user", "list", "--columns=application,branch"], text=True)
    def portal_mount():
        return [line for line in Path("/proc/self/mountinfo").read_text().splitlines()
                if f"/run/user/{os.getuid()}/doc " in line]
    portal_before = portal_mount()
    with tempfile.TemporaryDirectory(prefix="qt-flatpak-bus-") as private:
        root = Path(private)
        for name in ("home", "runtime", "data", "config", "cache", "flatpak"):
            (root / name).mkdir(mode=0o700)
        env = {"PATH": os.environ["PATH"], "HOME": str(root / "home"),
               "XDG_RUNTIME_DIR": str(root / "runtime"), "XDG_DATA_HOME": str(root / "data"),
               "XDG_CONFIG_HOME": str(root / "config"), "XDG_CACHE_HOME": str(root / "cache"),
               "FLATPAK_USER_DIR": str(root / "flatpak"), "QT_FLATPAK_PRIVATE_BUS": "1"}
        result = sp.run(["dbus-run-session", "--", sys.executable, __file__, str(a.staging.resolve()), str(a.output.resolve()), "--bundle"], env=env)
    after = sp.check_output(["flatpak", "--user", "list", "--columns=application,branch"], text=True)
    assert before == after, "Normal user Flatpak installation changed"
    assert portal_before == portal_mount(), "Host document portal mount changed"
    raise SystemExit(result.returncode)
staging, out = a.staging.resolve(strict=True), a.output.resolve()
out.mkdir(parents=True, exist_ok=True)
if not a.bundle:
    assert (staging / "files/bin/qt").is_file(), "Staged /app/bin/qt missing"
with tempfile.TemporaryDirectory(prefix="qt-flatpak-") as tmp, private_display(60) as (display, d):
    root = Path(tmp)
    project, home, agent = (root / name for name in ("project-first", "home", "agent"))
    for path in (project, home, agent):
        path.mkdir()
    draft = project / "draft.md"
    original = "# Local draft\n\nQuiet harbor.\n"
    draft.write_text(original)
    env = dict(PATH=os.environ["PATH"], HOME=str(home), DISPLAY=display,
               XDG_RUNTIME_DIR=str(root / "runtime"), XDG_DATA_HOME=str(root / "data"),
               XDG_CONFIG_HOME=str(root / "config"), XDG_CACHE_HOME=str(root / "cache"),
               FLATPAK_USER_DIR=str(root / "flatpak"))
    for name in ("runtime", "data", "config", "cache", "flatpak"):
        (root / name).mkdir(mode=0o700)
    if a.bundle:
        env["DBUS_SESSION_BUS_ADDRESS"] = os.environ["DBUS_SESSION_BUS_ADDRESS"]
        install = ["flatpak", "--user", "install", "--bundle", "--no-deps", "--no-related", "--assumeyes", str(staging)]
        with (out / "install.log").open("w") as log:
            sp.run(install, env=env, cwd=project, stdout=log, stderr=sp.STDOUT, check=True)
        app_id = "dev.qt_agent.qt"
        location = sp.check_output(["flatpak", "--user", "info", "--show-location", app_id], env=env, text=True).strip()
        binary = Path(location) / "files/bin/qt"
        assert binary.is_file() and Path(location).is_relative_to(root / "flatpak"), location
        base = ["flatpak", "run", "--user", "--die-with-parent", "--socket=x11", "--device=dri", "--share=ipc", "--unshare=network", "--no-documents-portal", "--no-a11y-bus", "--no-session-bus",
                f"--filesystem={root}", f"--env=HOME={home}", f"--env=QT_CODING_AGENT_DIR={agent}",
                "--env=WGPU_BACKEND=vulkan", "--env=PI_OFFLINE=1"]
        version = sp.check_output(base + ["--command=qt-cli", app_id, "--version"], env=env, cwd=project, text=True).strip()
        assert version == "0.1.0", version
        (out / "cli-version.txt").write_text(version + "\n")
        command = base + [app_id, "--cwd", str(project), "--no-extensions", "--offline"]
    else:
        binary = staging / "files/bin/qt"
        command = ["flatpak", "build", "--runtime", "--die-with-parent", "--socket=x11",
                   "--device=dri", "--share=ipc", "--unshare=network", f"--filesystem={root}",
                   f"--env=HOME={home}", f"--env=QT_CODING_AGENT_DIR={agent}",
                   "--env=WGPU_BACKEND=vulkan", "--env=PI_OFFLINE=1", str(staging),
                   "/app/bin/qt", "--cwd", str(project), "--no-extensions", "--offline"]
    (out / "command.txt").write_text("\n".join(command) + "\n")
    with (out / "app.log").open("w") as log, child(command, env=env, cwd=project, stdout=log, stderr=sp.STDOUT) as app:
        ui = Desktop(d, window(display, app))
        def shot(name):
            time.sleep(.8)
            path = out / (name + ".png")
            sp.run(["import", "-display", display, "-window", hex(ui.win), path], check=True)
            return sp.check_output(["tesseract", path, "stdout", "--psm", "11"], stderr=sp.DEVNULL, text=True).lower()
        text = shot("rendered")
        assert "project-first" in text or "projectfirst" in text.replace("-", ""), text
        assert "draft.md" in text or "draftmd" in text.replace(".", ""), text
        ui.key("k", "Control_L")
        time.sleep(.5)
        for c in "draft.md":
            ui.key("period" if c == "." else c)
            time.sleep(.03)
        ui.key("Return")
        time.sleep(1)
        text = shot("opened")
        assert "quiet harbor" in text, text
        ui.click(500, 220)
        ui.key("Home", "Control_L")
        ui.key("x")
        ui.key("s", "Control_L")
        expected = "# xLocal draft\n\nQuiet harbor.\n"
        deadline = time.monotonic() + 10
        while draft.read_text() != expected and time.monotonic() < deadline:
            time.sleep(.1)
        assert draft.read_text() == expected, repr(draft.read_text())
        shot("saved")
    (out / "binary-sha256.txt").write_text(fingerprint(binary) + "\n")
print("PASS staged Flatpak rendered, opened, edited and saved a local Markdown document")
