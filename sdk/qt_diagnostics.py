"""Shared Breakwater fixture for the three distinct kinds of writing feedback."""
import csv
import io
import subprocess as sp
import json
import time
from qt_novelist import copy


class Diagnostics:
    def __init__(self):
        self.posts = []

    def respond(self, handler):
        if handler.path != "/v1/chat/completions":
            handler.send_error(404)
            return
        self.posts.append(json.loads(handler.rfile.read(int(handler.headers["Content-Length"]))))
        handler.send_response(200)
        handler.send_header("Content-Type", "text/event-stream")
        handler.end_headers()
        answer = {"findings": [{"quote": "tern", "advice": "Consider the image."}]}
        data = json.dumps({"choices": [{"delta": {"content": json.dumps(answer)}}]})
        handler.wfile.write(("data: " + data + "\n\n").encode())
        handler.wfile.write(b'data: {"choices":[{"delta":{},"finish_reason":"stop"}]}\n\ndata: [DONE]\n\n')

    def wording(self, ui, display, palette, shot):
        palette(ui, "outline")
        ui.click(1190, 114)
        time.sleep(.45)
        for key in "reef":
            ui.key(key)
            time.sleep(.1)
        shot("wording")
        ui.click(1090, 275)
        shot("rule")
        assert copy(ui, display) == "reef"
        assert not self.posts

    def advice(self, ui, display, shot):
        def press(word):
            image = sp.check_output(["import", "-display", display, "-window", hex(ui.win), "png:-"])
            rows = sp.check_output(["tesseract", "stdin", "stdout", "--psm", "11", "tsv"],
                                   input=image, stderr=sp.DEVNULL).decode()
            for row in csv.DictReader(io.StringIO(rows), delimiter="\t"):
                if int(row["left"]) > 1015 and row["text"].lower() == word:
                    ui.click(int(row["left"]) + 6, int(row["top"]) + 5)
                    return
            raise AssertionError(word)
        ui.click(1110, 378)
        time.sleep(.6)
        ui.click(1050, 178)
        shot("style")
        press("preview")
        shot("preview")
        assert not self.posts
        press("send")
        shot("suggestion")
        assert len(self.posts) == 1 and not self.posts[0].get("tools")
        assert "Someone else" not in str(self.posts[0])
        press("show")
        shot("evidence")
        assert copy(ui, display) == "tern"
