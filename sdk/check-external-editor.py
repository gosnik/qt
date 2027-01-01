"""Exercise the unsent external editor on a private Xvfb display."""
import argparse
import os
from pathlib import Path
import subprocess
import tempfile
import time

from qt_xvfb import Desktop, child, private_display, window


def wait_for(path):
    for _ in range(150):
        if path.exists():
            return
        time.sleep(.1)
    raise RuntimeError(f"Timed out waiting for {path.name}")


def check(binary, output):
    output.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory() as tmp, private_display(60) as (display, d):
        root = Path(tmp)
        project = root / "project-first"
        project.mkdir()
        home = root / "agent"
        home.mkdir()
        editor = root / "editor"
        editor.write_text("""#!/usr/bin/env python3
import os, pathlib, sys, time
root = pathlib.Path(os.environ['EDITOR_FIXTURE'])
path = pathlib.Path(sys.argv[1])
(root / 'input').write_text(path.read_text())
(root / 'path').write_text(str(path))
(root / 'started').touch()
while not (root / 'release').exists():
    time.sleep(.05)
path.write_text('external revision\\n')
""")
        editor.chmod(0o700)
        env = dict(HOME=tmp, PATH=os.environ["PATH"], DISPLAY=display,
                   QT_CODING_AGENT_DIR=str(home), XDG_RUNTIME_DIR=tmp,
                   WGPU_BACKEND="vulkan", VISUAL=str(editor), EDITOR_FIXTURE=tmp)
        with (root / "log").open("w") as log, child([binary, "--cwd", project], env=env, cwd=project, stdout=log, stderr=log) as app:
            ui = Desktop(d, window(display, app))
            time.sleep(1)
            ui.click(1036, 105)
            time.sleep(1)
            ui.click(1039, 749)
            time.sleep(.4)
            for key in "original":
                ui.key(key)
                time.sleep(.04)
            subprocess.run(["import", "-display", display, "-window", hex(ui.win),
                            output / "before.png"], check=True)
            ui.key("g", "Control_L")
            wait_for(root / "started")
            assert (root / "input").read_text() == "original", repr((root / "input").read_text())
            # Change the live composer while the editor is open.
            ui.key("x")
            (root / "release").touch()
            time.sleep(1.5)
            assert not Path((root / "path").read_text()).exists()
            subprocess.run(["import", "-display", display, "-window", hex(ui.win),
                            output / "conflict.png"], check=True)
            labels = subprocess.check_output(
                ["tesseract", output / "conflict.png", "stdout"], text=True
            )
            assert "Review external edit" in labels, labels
            # A second editor cannot open until the conflict is resolved.
            (root / "started").unlink()
            ui.key("g", "Control_L")
            time.sleep(.5)
            assert not (root / "started").exists()
        print("External editor launch, private file cleanup and conflict guard verified")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("output", type=Path)
    args = parser.parse_args()
    check(args.binary.resolve(strict=True), args.output.resolve())
