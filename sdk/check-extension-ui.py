"""Exercise extension presentation contributions on an isolated Linux desktop."""

import argparse
import os
from pathlib import Path
import subprocess
import tempfile
import time
import json
import threading
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

from qt_xvfb import Desktop, X, child, fingerprint, private_display, window


class Provider(BaseHTTPRequestHandler):
    def do_GET(self):
        self.send_response(200)
        self.end_headers()
        self.wfile.write(b'{"data":[]}')

    def do_POST(self):
        self.server.requests.append(
            json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        )
        self.send_response(200)
        self.send_header("Content-Type", "text/event-stream")
        self.end_headers()
        self.wfile.write(
            b'data: {"choices":[{"index":0,"delta":{"content":"Fixture reply"},"finish_reason":"stop"}]}\n\ndata: [DONE]\n\n'
        )


def check(binary, output):
    output.mkdir(parents=True, exist_ok=True)
    with (
        tempfile.TemporaryDirectory() as tmp,
        private_display(60) as (display, d),
        ThreadingHTTPServer(("127.0.0.1", 0), Provider) as server,
    ):
        server.requests = []
        threading.Thread(target=server.serve_forever, daemon=True).start()
        root = Path(tmp)
        home, project = root / "home", root / "project-first"
        home.mkdir()
        (home / "models.json").write_text(
            json.dumps(
                {
                    "providers": {
                        "openrouter": {
                            "apiKey": "fixture",
                            "baseUrl": f"http://127.0.0.1:{server.server_port}",
                        }
                    }
                }
            )
        )
        (home / "settings.json").write_text(
            json.dumps({"defaultProvider": "openrouter", "defaultModel": "test/model"})
        )
        project.mkdir()
        (project / "note.md").write_text("A local note.\n")
        extension = root / "presentation.rhai"
        extension.write_text("""
            fn activate() {
                ctx::ui::setStatus(#{statusKey: "fixture", statusText: "Fixture status"});
                ctx::ui::setWidget(#{key: "fixture", content: ["Fixture widget"]});
                registerShortcut("f8", "fill_editor", "Fill composer");
                registerShortcut("f9", "show_editor", "Show editor");
                registerShortcut("f7", "custom_dialog", "Open custom dialog");
                registerShortcut("f6", "dialogs", "Exercise dialogs");
                ctx::ui::addAutocompleteProvider(#{handler: "complete"});
                on("input", "input_hook");
            }
            fn complete(e) {
                if e.lines[0].starts_with("/fixture ") {
                    return #{prefix: e.lines[0], items: [#{value: "/fixture beacon", label: "Fixture completion"}]};
                }
            }
            fn input_hook(e) {
                if e.text == "transform" { return #{action: "transform", text: "transformed"}; }
                if e.text == "transformed" { return #{action: "handled"}; }
                if e.text == "consume" { return #{action: "handled"}; }
                #{action: "continue"}
            }
            fn custom_dialog(e) {
                let answer = ctx::ui::custom(#{handler: "choose"});
                let text = if answer == () { "Custom cancelled" } else { answer };
                ctx::ui::setEditorText(#{text: text});
            }
            fn choose(e) {
                if e.type == "render" { return #{lines: ["Pick harbour"]}; }
                if e.data == "\\r" { return #{done: true, value: "Harbour chosen"}; }
                #{handled: true}
            }
            fn dialogs(e) {
                let selection = ctx::ui::select(#{title: "Fixture select", options: ["First", "Second"]});
                let confirmed = ctx::ui::confirm(#{title: "Fixture confirm", message: "Confirm fixture"});
                let input = ctx::ui::input(#{title: "Fixture input", placeholder: "Enter value"});
                let edited = ctx::ui::editor(#{title: "Fixture multiline", prefill: "Original"});
                let cancelled = ctx::ui::input(#{title: "Cancel fixture", placeholder: "Cancel me"});
                ctx::ui::setEditorText(#{text: `Dialog results: ${selection} ${confirmed} ${input} ${edited} cancel=${cancelled == ()}`});
            }
            fn fill_editor(e) {
                ctx::ui::setEditorText(#{text: "Fixture composer"});
            }
            fn show_editor(e) {
                ctx::ui::setEditorComponent(#{handler: "editor"});
            }
            fn editor(e) {
                if e.type == "render" { return #{lines: ["Fixture editor"]}; }
                if e.data == "\\r" { return #{done: "Completed fixture editor"}; }
                #{handled: true}
            }
        """)
        env = dict(
            HOME=tmp,
            PATH=os.environ["PATH"],
            DISPLAY=display,
            QT_CODING_AGENT_DIR=str(home),
            XDG_RUNTIME_DIR=tmp,
            WGPU_BACKEND="vulkan",
        )
        with child(
            [binary, "--cwd", project, "--extension", extension], env=env, cwd=project
        ) as app:
            ui = Desktop(d, window(display, app))
            X.XResizeWindow(d, ui.win, 1320, 990)
            X.XFlush(d)
            time.sleep(2)
            ui.click(1036, 105)
            time.sleep(1)

            def capture(name):
                time.sleep(1)
                path = output / (name + ".png")
                subprocess.run(
                    ["import", "-display", display, "-window", hex(ui.win), path],
                    check=True,
                )
                return subprocess.check_output(
                    ["tesseract", path, "stdout"], stderr=subprocess.DEVNULL, text=True
                )

            text = capture("initial")
            assert "Fixture status" in text, text
            assert "Fixture widget" in text, text
            for key, expected in [("Return", "Harbour chosen"), ("Escape", "Custom cancelled")]:
                ui.key("F7")
                text = capture("custom-" + key)
                assert "pick harbour" in text.lower(), text
                ui.key(key)
                text = capture("answer-" + key)
                assert expected.lower() in text.lower() and "pick harbour" not in text.lower(), text
            assert not server.requests
            ui.key("F8")
            text = capture("composer")
            assert "Fixture composer" in text, text
            ui.key("F9")
            text = capture("editor")
            assert "Fixture editor" in text, text
            # Locate the scripted control independently of the widget stack height.
            words = subprocess.check_output(
                ["tesseract", output / "editor.png", "stdout", "tsv"],
                stderr=subprocess.DEVNULL, text=True,
            )
            editor = next(
                row for row in (line.split("\t") for line in words.splitlines()[1:])
                if len(row) == 12 and row[-1].lower() == "editor" and int(row[6]) > 920
            )
            ui.click(int(editor[6]) + 3, int(editor[7]) + 3)
            ui.key("Return")
            text = capture("completed")
            assert "completed fixture editor" in text.lower(), text
            ui.key("F6")
            text = capture("select")
            assert "Fixture select" in text, text
            ui.click(525, 497)
            ui.click(525, 527)
            capture("confirm")
            ui.click(515, 523)
            capture("input")
            ui.click(570, 482)
            for key in "beacon":
                ui.key(key)
            ui.click(525, 510)
            capture("multiline")
            ui.click(550, 430)
            ui.key("a", "Control_L")
            for key in "revised":
                ui.key(key)
            ui.click(525, 567)
            text = capture("cancel")
            assert "Cancel fixture" in text, text
            ui.key("Escape")
            text = capture("results")
            assert (
                "Dialog results" in text
                and "Second" in text
                and "beacon" in text
                and "revised" in text
                and "true" in text
            ), text
            ui.click(1100, 870)
            ui.key("a", "Control_L")
            for key in ["slash", "f", "i", "x", "t", "u", "r", "e", "space"]:
                ui.key(key)
            text = capture("completion")
            assert "Fixture completion" in text, text
            ui.key("Escape")
            ui.key("a", "Control_L")
            for key in "consume":
                ui.key(key)
            ui.key("Return")
            capture("handled")
            assert not server.requests, server.requests
            ui.click(1100, 870)
            for key in "transform":
                ui.key(key)
            ui.key("Return")
            capture("transformed")
            for _ in range(50):
                if server.requests:
                    break
                time.sleep(0.1)
            assert len(server.requests) == 1, server.requests
            users = [
                m["content"]
                for m in server.requests[0]["messages"]
                if m["role"] == "user"
            ]
            assert users == ["transformed"], users
        server.shutdown()
        print(f"Binary {fingerprint(binary)}; screenshots in {output}")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("output", type=Path)
    args = parser.parse_args()
    check(args.binary.resolve(strict=True), args.output.resolve())
