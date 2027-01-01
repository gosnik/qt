"""Exercise slash completion on an isolated desktop with a local extension."""
import argparse
import json
import importlib.util
import os
from pathlib import Path
import subprocess
import tempfile
import threading
import time
from http.server import ThreadingHTTPServer

from qt_xvfb import Desktop, X, child, fingerprint, private_display, window


def check(binary, output):
    output.mkdir(parents=True, exist_ok=True)
    spec = importlib.util.spec_from_file_location("input_fixture", Path(__file__).with_name("check-desktop-input.py"))
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    with (tempfile.TemporaryDirectory() as tmp, private_display(60) as (display, d),
          ThreadingHTTPServer(("127.0.0.1", 0), module.Provider) as server):
        server.turns = []
        server.ready = threading.Event()
        server.ready.set()
        threading.Thread(target=server.serve_forever, daemon=True).start()
        root = Path(tmp)
        home, project = root / "qt", root / "project-first"
        home.mkdir()
        project.mkdir()
        (project / "beacon log.md").write_text("Saved beacon")
        (home / "models.json").write_text(json.dumps({"providers": {
            "openrouter": {"apiKey": "fixture", "baseUrl": f"http://127.0.0.1:{server.server_port}"}
        }}))
        (home / "settings.json").write_text(json.dumps({
            "defaultProvider": "openrouter", "defaultModel": "test/model"
        }))
        extension = root / "completion.rhai"
        extension.write_text('''
            fn activate() {
                ctx::ui::addAutocompleteProvider(#{handler: "complete"});
            }
            fn complete(e) {
                if e.lines[0].starts_with("/fixture ") {
                    return #{prefix: e.lines[0], items: [#{value: "/fixture lighthouse", label: "Fixture lighthouse"}]};
                }
                ()
            }
        ''')
        env = dict(HOME=tmp, PATH=os.environ["PATH"], DISPLAY=display, QT_CODING_AGENT_DIR=str(home),
                   XDG_RUNTIME_DIR=tmp, WGPU_BACKEND="vulkan")
        with child([binary, "--cwd", project, "--model", "openrouter/openai/gpt-5", "--extension", extension], env=env, cwd=project) as app:
            ui = Desktop(d, window(display, app))
            X.XResizeWindow(d, ui.win, 1320, 990)
            X.XFlush(d)
            time.sleep(1)
            ui.click(1036, 105)
            time.sleep(.7)

            def capture(label):
                time.sleep(.8)
                subprocess.run(["import", "-display", display, "-window", hex(ui.win),
                                output / (label + ".png")], check=True)

            def type_text(text):
                for ch in text:
                    key = {"/": "slash", " ": "space", "_": "underscore"}.get(ch, ch)
                    if ch == "@":
                        ui.key("2", "Shift_L")
                    else:
                        ui.key(key)
                    time.sleep(.04)

            def fill(text):
                ui.key("a", "Control_L")
                type_text(text)
                time.sleep(1)

            ui.click(1100, 850)
            fill("read @bea")
            capture("path")
            ui.key("Tab")
            capture("path-inserted")
            for text in ("/thinking ", "/model ", "/llama run ", "/fixture "):
                fill(text)
                capture(text.strip().replace("/", "").replace(" ", "-"))
            ui.click(1100, 850)
            time.sleep(.4)
            ui.key("Down")
            time.sleep(.4)
            ui.key("Tab")
            time.sleep(.4)
            capture("inserted")
            ui.click(1000, 700)
            capture("mouse-inserted")
            ui.click(1100, 850)
            fill("/fixture ")
            ui.key("Escape")
            capture("cancelled")
            ui.click(1100, 850)
            fill("/model")
            time.sleep(.4)
            ui.key("Return")
            capture("model-picker")
        print(f"Binary {fingerprint(binary)}; inspect screenshots in {output}")
        assert not server.turns, "Slash completion unexpectedly sent a provider prompt"
        server.shutdown()


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("output", type=Path)
    args = parser.parse_args()
    check(args.binary.resolve(strict=True), args.output.resolve())
