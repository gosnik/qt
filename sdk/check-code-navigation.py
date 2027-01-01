"""Exercise indexed source navigation on a private Xvfb display."""
import argparse
import os
from pathlib import Path
import subprocess
import tempfile
import time

from qt_xvfb import Desktop, X, XT, child, fingerprint, private_display, window


def check(binary, out, steps, rust=False, fallback=False):
    out.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory() as tmp, private_display(60) as (display, d):
        root = Path(tmp)
        home, project = root / "agent", root / "project-first"
        home.mkdir()
        project.mkdir()
        if rust:
            (project / "Cargo.toml").write_text('[package]\nname = "navigation_fixture"\nversion = "0.1.0"\nedition = "2021"\n')
            (project / "lib.rs").write_text('pub mod a; pub mod b; pub mod c;\n')
            (project / "Cargo.toml").write_text((project / "Cargo.toml").read_text() + '[lib]\npath = "lib.rs"\n')
            (project / "a.rs").write_text('pub fn alpha() -> i32 { crate::b::beta() }\npub const CALLBACK: fn() -> i32 = crate::b::beta;\n')
            (project / "b.rs").write_text('pub fn beta() -> i32 { crate::c::gamma() }\n')
            (project / "c.rs").write_text('pub fn gamma() -> i32 { 42 }\n')
        else:
            (project / "a.ts").write_text("export function alpha() { return beta(); }\n")
            (project / "b.ts").write_text("export function beta() { return gamma(); }\n")
            (project / "c.ts").write_text("export function gamma() { return 42; }\n")
        env = dict(HOME=tmp, PATH=os.environ["PATH"], DISPLAY=display, QT_CODING_AGENT_DIR=str(home),
                   XDG_RUNTIME_DIR=tmp, WGPU_BACKEND="vulkan", PI_OFFLINE="1")
        if rust:
            for key in ("CARGO_HOME", "RUSTUP_HOME", "LD_LIBRARY_PATH"):
                if key in os.environ:
                    env[key] = os.environ[key]
            env["CARGO_NET_OFFLINE"] = "true"
        if fallback:
            shim = root / "shim"
            shim.mkdir()
            analyzer = shim / "rust-analyzer"
            analyzer.write_text('#!/bin/sh\nexit 1\n')
            analyzer.chmod(0o755)
            env["PATH"] = str(shim) + os.pathsep + env["PATH"]
        with child([binary, "--cwd", project], env=env, cwd=project) as app:
            ui = Desktop(d, window(display, app))
            def shot(name):
                time.sleep(.8)
                subprocess.run(["import", "-display", display, "-window", hex(ui.win), str(out / (name + ".png"))], check=True)
            time.sleep(8)  # Allow the project's background index to finish.
            shot("initial")
            for step in steps:
                name, value = step.split(":", 1)
                if name == "wait":
                    time.sleep(float(value))
                elif name == "ctrl":
                    ctrl = X.XKeysymToKeycode(d, X.XStringToKeysym(b"Control_L"))
                    XT.XTestFakeKeyEvent(d, ctrl, 1, 0)
                    X.XFlush(d)
                    time.sleep(.15)
                    ui.key(value)
                    time.sleep(.15)
                    XT.XTestFakeKeyEvent(d, ctrl, 0, 0)
                    X.XFlush(d)
                elif name == "symbol":
                    ctrl = X.XKeysymToKeycode(d, X.XStringToKeysym(b"Control_L"))
                    XT.XTestFakeKeyEvent(d, ctrl, 1, 0)
                    ui.key("o", "Shift_L")
                    XT.XTestFakeKeyEvent(d, ctrl, 0, 0)
                    X.XFlush(d)
                elif name == "find":
                    for letter in value:
                        ui.key("period" if letter == "." else letter)
                        time.sleep(.05)
                elif name == "key":
                    ui.key(value)
                elif name == "shift":
                    ui.key(value, "Shift_L")
                else:
                    ui.click(*map(int, value.split(",")))
                shot(name + "-" + value if name in ("key", "shift", "ctrl", "find") else name)
    print(f"{fingerprint(binary)} navigation captures saved")


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("binary", type=Path)
    p.add_argument("output", type=Path)
    p.add_argument("--step", action="append", default=[])
    p.add_argument("--rust", action="store_true")
    p.add_argument("--fallback", action="store_true")
    a = p.parse_args()
    check(a.binary.resolve(strict=True), a.output.resolve(), a.step, a.rust, a.fallback)
