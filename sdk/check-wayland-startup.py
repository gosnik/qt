#!/usr/bin/env python3
"""Check native Wayland startup and actionable renderer failure handling."""
import argparse
import http.client
import json
import os
from pathlib import Path
import re
import signal
import subprocess as sp
import tempfile
import time

from qt_wayland import private_wayland
from qt_xvfb import child, fingerprint, private_display


def run_command(binary, args, env, cwd):
    return sp.run([str(binary), *args], cwd=cwd, env=env,
                  stdout=sp.PIPE, stderr=sp.PIPE, text=True, timeout=15)


def tree_hash(root):
    return sorted((str(path.relative_to(root)), path.read_bytes())
                  for path in root.rglob("*") if path.is_file())


def check_server(binary, option, env, project):
    # Exercise a real ephemeral listener without access to agent tools.
    log = project.parent / "server.log"
    args = [binary, option, "--offline", "--no-extensions", "--no-agent",
            "--host", "127.0.0.1", "--port", "0"]
    with log.open("w") as output, child(args, cwd=project, env=env, stderr=output) as server:
        for _ in range(100):
            match = re.search(r"listening on http://127\.0\.0\.1:(\d+)", log.read_text())
            if match or server.poll() is not None:
                break
            time.sleep(.1)
        if not match or server.poll() is not None:
            raise RuntimeError(f"Headless {option} did not start")
        conn = http.client.HTTPConnection("127.0.0.1", int(match[1]), timeout=4)
        try:
            conn.request("GET", "/health")
            response = conn.getresponse()
            status = json.load(response)
            if response.status != 200 or status["status"] != "ok" or status["agent"] or status["workers"]:
                raise RuntimeError(f"Unexpected {option} health response")
        finally:
            conn.close()
        server.send_signal(signal.SIGINT)
        if server.wait(timeout=10) != 0:
            raise RuntimeError(f"Headless {option} did not shut down cleanly")
        return dict(health="ok", exit=0)


def check_missing(binary, env):
    with tempfile.TemporaryDirectory() as folder:
        root = Path(folder)
        project = root / "project"
        project.mkdir()
        (project / "article.md").write_text("Unregistered draft.\n")
        home = root / "home"
        home.mkdir()
        env.update(HOME=str(home), QT_CODING_AGENT_DIR=str(home / "agent"))
        before = tree_hash(project)
        missing = run_command(binary, ["--cwd", str(project), "--offline", "--no-extensions"], env, project)
        combined = missing.stdout + missing.stderr
        if (missing.returncode != 1 or "QT cannot find a usable graphics adapter" not in combined
                or "Vulkan" not in combined or "panicked" in combined):
            raise RuntimeError(f"Missing adapter returned {missing.returncode}: {combined[-1000:]}")
        for option in ("--version", "--help"):
            check = run_command(binary, [option], env, project)
            if check.returncode or not check.stdout.strip():
                raise RuntimeError(f"{option} failed with missing graphics adapter")
        if tree_hash(project) != before or (home / "agent").exists():
            raise RuntimeError("Missing adapter registered a project or changed the draft")
        return dict(exit=1, diagnostic=True, metadata_commands=True, project_unchanged=True,
                    agent_home_absent=True)


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("binary", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--incompatible-icd", type=Path)
    parser.add_argument("--incompatible-adapter")
    args = parser.parse_args()
    binary = args.binary.resolve(strict=True)
    result = {"binary_sha256": fingerprint(binary), "incompatible": {}}
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp)
        project = root / "project"
        project.mkdir()
        (project / "article.md").write_text("Wayland startup check.\n")
        home = root / "home"
        home.mkdir()
        with private_wayland(sample_pixels=True) as (env, wayland):
            # Only connect to the private compositor. Do not carry graphics
            # overrides or user account configuration into the normal run.
            launch_env = {k: env[k] for k in ("XDG_RUNTIME_DIR", "WAYLAND_DISPLAY", "XDG_SESSION_TYPE")}
            launch_env.update(HOME=str(home), PATH=os.environ["PATH"],
                              QT_CODING_AGENT_DIR=str(home / "agent"))
            command = ["--cwd", str(project), "--offline", "--no-extensions"]
            with child([binary, *command], env=launch_env, cwd=project) as app:
                wayland.attach(app, expected_rect=dict(x=0, y=0, width=1320, height=880))
                for _ in range(60):
                    wayland.check()
                    if len(set(wayland.xdisplay.pixels(0, 0, 1320, 880))) > 40:
                        break
                    time.sleep(.1)
                else:
                    raise RuntimeError("Native Wayland surface is blank")
                result["normal"] = {"focused": True, "nonblank": True}
            overrides = {}
            if args.incompatible_icd:
                overrides["VK_DRIVER_FILES"] = str(args.incompatible_icd.resolve(strict=True))
            if args.incompatible_adapter:
                overrides["WGPU_ADAPTER_NAME"] = args.incompatible_adapter
            for key, value in overrides.items():
                bad_env = dict(launch_env, **{key: value})
                for option in ("--version", "--help"):
                    check = run_command(binary, [option], bad_env, project)
                    if check.returncode or not check.stdout.strip():
                        raise RuntimeError(f"{option} failed with {key}")
                bad = run_command(binary, command, bad_env, project)
                combined = bad.stdout + bad.stderr
                if (bad.returncode != 1 or "QT cannot display a window" not in combined
                        or "Mesa" not in combined or "panicked" in combined):
                    raise RuntimeError(f"{key} returned {bad.returncode}: {combined[-1000:]}")
                result["incompatible"][key] = dict(exit=1, diagnostic=True, metadata_commands=True)
            missing_driver = dict(WGPU_BACKEND="vulkan", VK_DRIVER_FILES=str(root / "missing-vulkan.json"))
            result["missing_adapter"] = {
                "wayland": check_missing(binary, dict(launch_env, **missing_driver))
            }
            with private_display(60) as (display, _):
                result["missing_adapter"]["x11"] = check_missing(
                    binary, dict(DISPLAY=display, PATH=os.environ["PATH"], **missing_driver))
            # A nonexistent display also catches accidental window initialization
            # when no incompatible graphics driver is installed on the host.
            hidden = dict(launch_env, WAYLAND_DISPLAY=str(root / "missing"), **missing_driver)
            result["headless"] = {mode: check_server(binary, mode, hidden, project)
                                  for mode in ("serve", "--headless")}
            if (project / "article.md").read_bytes() != b"Wayland startup check.\n":
                raise RuntimeError("Opening the desktop changed the original draft")
            result["draft_unchanged"] = True
    args.output.parent.mkdir(parents=True, exist_ok=True)
    args.output.write_text(json.dumps(result, indent=2) + "\n")
    print(args.output)


if __name__ == "__main__":
    main()
