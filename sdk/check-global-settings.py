"""Exercise General settings persistence on a private Xvfb desktop."""

import argparse, json, os, subprocess, tempfile, time, threading, csv, io
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from qt_xvfb import Desktop, X, XT, child, fingerprint, private_display, window


class Provider(BaseHTTPRequestHandler):
    posts = 0

    def do_GET(self):
        body = json.dumps(
            {"data": [{"id": "test/model", "context_length": 32000}]}
        ).encode()
        self.send_response(200)
        self.end_headers()
        self.wfile.write(body)

    def do_POST(self):
        self.__class__.posts += 1
        self.send_error(500)


def check(binary, output):
    output.mkdir(parents=True, exist_ok=True)
    with (
        tempfile.TemporaryDirectory() as tmp,
        private_display(60) as (display, d),
        ThreadingHTTPServer(("127.0.0.1", 0), Provider) as server,
    ):
        threading.Thread(target=server.serve_forever, daemon=True).start()
        root = Path(tmp)
        home = root / "qt"
        project = root / "project-first"
        home.mkdir()
        project.mkdir()
        (project / "main.rs").write_text(
            'fn main() { println!("settings fixture"); }\n'
        )
        (home / "models.json").write_text(
            json.dumps(
                {
                    "providers": {
                        "openrouter": {
                            "apiKey": "dummy",
                            "baseUrl": f"http://127.0.0.1:{server.server_port}",
                        }
                    }
                }
            )
        )
        (home / "settings.json").write_text(
            json.dumps({"defaultProvider": "openrouter", "defaultModel": "test/model"})
        )
        env = dict(
            os.environ,
            HOME=tmp,
            QT_CODING_AGENT_DIR=str(home),
            XDG_RUNTIME_DIR=tmp,
            DISPLAY=display,
            WGPU_BACKEND="vulkan",
        )
        env.pop("WAYLAND_DISPLAY", None)

        def shot(app, label):
            time.sleep(0.5)
            subprocess.run(
                [
                    "import",
                    "-display",
                    display,
                    "-window",
                    hex(app.win),
                    str(output / (label + ".png")),
                ],
                check=True,
            )

        def ocr(path):
            return subprocess.check_output(
                ["tesseract", str(path), "stdout"], stderr=subprocess.DEVNULL, text=True
            ).lower()

        def locate(app, label):
            p = output / "locate.png"
            shot(app, "locate")
            rows = list(
                csv.DictReader(
                    io.StringIO(
                        subprocess.check_output(
                            ["tesseract", str(p), "stdout", "tsv"],
                            stderr=subprocess.DEVNULL,
                            text=True,
                        )
                    ),
                    delimiter="\t",
                )
            )
            words = label.lower().split()
            for i in range(len(rows) - len(words) + 1):
                r = rows[i : i + len(words)]
                if [x["text"].lower() for x in r] == words:
                    return int(r[0]["left"]) + int(r[0]["width"]) // 2, int(
                        r[0]["top"]
                    ) + int(r[0]["height"]) // 2
            raise AssertionError("label not visible: " + label)

        with child(
            [
                binary,
                "--cwd",
                project,
                "--no-extensions",
                "--model",
                "openrouter/test/model",
            ],
            env=env,
            cwd=project,
        ) as proc:
            ui = Desktop(d, window(display, proc))
            X.XResizeWindow(d, ui.win, 1320, 990)
            X.XFlush(d)
            time.sleep(1)
            ui.click(1036, 105)
            time.sleep(0.5)
            ui.click(1100, 850)
            ui.key("slash")
            for ch in "settings":
                ui.key(ch)
            ui.key("Return")
            time.sleep(0.7)
            x, y = locate(ui, "general")
            ui.click(x, y)
            time.sleep(0.5)
            shot(ui, "general-before")
            text = ocr(output / "general-before.png")
            assert "interface font" in text and "code font" in text

            def click(x, y):
                ui.click(x, y)
                time.sleep(0.45)

            def click_label(label):
                click(*locate(ui, label))

            for label in ("Resize images", "Auto-compaction", "Auto-retry"):
                click_label(label)
            x, y = locate(ui, "100%")
            click(x + 40, y)  # Zoom +
            x, y = locate(ui, "500")
            click(x, y)
            click_label("100")
            _, y = locate(ui, "Steering")
            click(1135, y)  # All
            click(1148, y + 30)  # Follow-up All
            def font(label, family):
                _, y = locate(ui, label)
                click(1090, y)
                x, y = locate(ui, "Filter fonts")
                click(x + 30, y)
                for ch in family.lower():
                    ui.key("space" if ch == " " else ch)
                    time.sleep(.04)
                click_label(family)
            font("Interface font", "DejaVu Sans")
            font("Code font", "DejaVu Sans Mono")
            shot(ui, "general-after")
        settings = json.loads((home / "settings.json").read_text())
        (output / "settings.json").write_text(json.dumps(settings, indent=2))
        assert settings["gui"] == {
            "fontFamily": "DejaVu Sans",
            "monoFontFamily": "DejaVu Sans Mono",
            "zoom": 1.05,
        }, settings
        assert settings["terminal"]["promptHistoryLimit"] == 100
        assert settings["images"]["autoResize"] is False
        assert settings["compaction"]["enabled"] is False
        assert settings["retry"]["enabled"] is False
        assert settings["steeringMode"] == settings["followUpMode"] == "all"
        with child(
            [
                binary,
                "--cwd",
                project,
                "--no-extensions",
                "--model",
                "openrouter/test/model",
            ],
            env=env,
            cwd=project,
        ) as proc:
            ui = Desktop(d, window(display, proc))
            time.sleep(1)
            ui.click(1036, 105)
            time.sleep(0.5)
            ui.click(1100, 850)
            ui.key("slash")
            for ch in "settings":
                ui.key(ch)
            ui.key("Return")
            time.sleep(0.7)
            x, y = locate(ui, "general")
            ui.click(x, y)
            shot(ui, "general-reopened")
            assert "interface font" in ocr(output / "general-reopened.png")
        reopened = ocr(output / "general-reopened.png")
        for label in ("105%", "dejavu sans mono", "100", "prompt history"):
            assert label in reopened, reopened
        assert json.loads((home / "settings.json").read_text()) == settings
        assert Provider.posts == 0
    print(
        f"Global settings persistence passed: {fingerprint(binary)}; evidence in {output}"
    )


if __name__ == "__main__":
    p = argparse.ArgumentParser()
    p.add_argument("binary", type=Path)
    p.add_argument("output", type=Path)
    a = p.parse_args()
    check(a.binary.resolve(strict=True), a.output.resolve())
