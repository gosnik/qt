"""Check Compose chrome and a real pending decision on an isolated desktop."""
import json
import os
from pathlib import Path
import runpy
import subprocess
import sys
import tempfile
import threading
import time
from http.server import ThreadingHTTPServer

from qt_xvfb import Desktop, X, XT, child, fingerprint, private_display, window

Provider = runpy.run_path(str(Path(__file__).with_name("check-tool-review.py")))["Provider"]


def check(binary, output):
    output.mkdir(exist_ok=True, parents=True)
    with (tempfile.TemporaryDirectory() as tmp, private_display(60) as (display, d),
          ThreadingHTTPServer(("127.0.0.1", 0), Provider) as server):
        server.calls = []
        threading.Thread(target=server.serve_forever, daemon=True).start()
        home, project = Path(tmp) / "agent", Path(tmp) / "project-first"
        home.mkdir()
        project.mkdir()
        (home / "models.json").write_text(json.dumps({"providers": {
            "openrouter": {"apiKey": "fixture", "baseUrl": f"http://127.0.0.1:{server.server_port}"}
        }}))
        (home / "settings.json").write_text(json.dumps({
            "defaultProvider": "openrouter", "defaultModel": "test/model", "retry": {"enabled": False}
        }))
        source = project / "Breakwater.md"
        source.write_bytes(Path("crates/qt-novel/tests/fixtures/outline-breakwater.md").read_bytes())
        guard = project / "A.rs"
        guard.write_text("before\noldA\nafter\n")
        env = dict(HOME=tmp, PATH=os.environ["PATH"], DISPLAY=display, QT_CODING_AGENT_DIR=str(home),
                   XDG_RUNTIME_DIR=tmp, WGPU_BACKEND="vulkan")
        with child([binary, "--cwd", project, "--queue-mutations", "--model", "openrouter/test/model",
                    "Edit A"], env=env, cwd=project) as app:
            ui = Desktop(d, window(display, app))

            def palette(query):
                ui.key("k", "Control_L")
                time.sleep(.5)
                for c in query:
                    ui.key({" ": "space", ".": "period"}.get(c, c))
                    time.sleep(.06)
                ui.key("Return")
                time.sleep(1)

            def shot(name):
                time.sleep(.7)
                path = output / f"{name}.png"
                subprocess.run(["import", "-display", display, "-window", hex(ui.win), path], check=True)
                return ui.pixels(0, 0, 350, 44), ui.pixels(0, 852, 206, 24)

            time.sleep(3)
            palette("breakwater.md")
            palette("compose")
            for theme in ("dark", "light"):
                if theme == "light":
                    palette("switch to light")
                ui.click(585, 244)
                visible, bar = shot(theme)
                ui.key("x")
                quiet, alert = shot(theme + "-quiet")
                ui.key("Escape")
                revealed, _ = shot(theme + "-escape")
                ui.key("y")
                shot(theme + "-again")
                XT.XTestFakeMotionEvent(d, -1, 770, 292, 0)
                X.XFlush(d)
                moved, _ = shot(theme + "-motion")
                print(theme, visible == quiet, visible == revealed, visible == moved, bar == alert, flush=True)
                assert visible != quiet and visible == revealed == moved
                assert bar == alert
            assert len(server.calls) == 2 and server.calls[1]["messages"][-1]["role"] == "tool"
            assert guard.read_text() == "before\noldA\nafter\n"
            assert not (project / "novel.json").exists()
        server.shutdown()
    print(fingerprint(binary), "quiet typing, alert and reveal passed")


if __name__ == "__main__":
    check(Path(sys.argv[1]).resolve(strict=True), Path(sys.argv[2]).resolve())
