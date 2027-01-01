"""Verify an after-provider hook stays with its originating thread on private Xvfb."""
import argparse
import json
import os
from pathlib import Path
import subprocess as sp
import tempfile
import threading
import time
from http.server import ThreadingHTTPServer
import runpy
from qt_xvfb import Desktop, X, child, fingerprint, private_display, window

Provider = runpy.run_path(str(Path(__file__).with_name("check-extension-working.py")))["Provider"]


class ToolProvider(Provider):
    def do_POST(self):
        payload = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        self.server.requests.append(payload)
        self.send_response(200)
        self.send_header("Content-Type", "text/event-stream")
        self.end_headers()
        if len(self.server.requests) == 1:
            self.server.started.set()
            self.server.release.wait(60)
            chunks = [
                {"choices": [{"index": 0, "delta": {"tool_calls": [{"index": 0,
                    "id": "call-owner", "type": "function",
                    "function": {"name": "owner_probe", "arguments": "{}"}}]}}]},
                {"choices": [{"index": 0, "delta": {}, "finish_reason": "tool_calls"}]},
            ]
        else:
            chunks = [{"choices": [{"index": 0, "delta": {"content": "Fixture reply"},
                                   "finish_reason": "stop"}]}]
        for chunk in chunks:
            self.wfile.write(("data: " + json.dumps(chunk) + "\n\n").encode())
        self.wfile.write(b"data: [DONE]\n\n")
        self.wfile.flush()


def check(binary, output, tool=False):
    output.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory() as tmp, private_display(60) as (display,d), ThreadingHTTPServer(("127.0.0.1",0),ToolProvider if tool else Provider) as server:
        server.requests=[]
        server.started=threading.Event()
        server.release=threading.Event()
        threading.Thread(target=server.serve_forever,daemon=True).start()
        root=Path(tmp)
        home,project=root/"home",root/"project-first"
        home.mkdir()
        project.mkdir()
        (home/"models.json").write_text(json.dumps({"providers":{"openrouter":{"apiKey":"fixture","baseUrl":f"http://127.0.0.1:{server.server_port}"}}}))
        (home/"settings.json").write_text(json.dumps({"defaultProvider":"openrouter","defaultModel":"test/model"}))
        extension=root/"owner.rhai"
        extension.write_text("""
            fn activate() { on("after_provider_response", "after"); }
            fn after(e) {
                ctx::ui::setStatus(#{statusKey: "owner", statusText: "Owner A waiting"});
                let answer = ctx::ui::confirm(#{title: "Owner A confirmation", message: "Answer for thread A"});
                if answer {
                    ctx::ui::setStatus(#{statusKey: "owner", statusText: "Owner A answer true"});
                } else {
                    ctx::ui::setStatus(#{statusKey: "owner", statusText: "Owner A answer false"});
                }
            }
        """)
        if tool:
            extension.write_text('''
                fn activate() {
                    registerTool(#{name: "owner_probe", description: "Ask the owner",
                        parameters: #{type: "object", properties: #{}}});
                }
                fn tool_owner_probe(args) {
                    let answer = ctx::ui::confirm(#{title: "Owner A confirmation", message: "Answer for thread A"});
                    if answer { "Owner A answer true" } else { "Owner A answer false" }
                }
            ''')
        env=dict(HOME=tmp,PATH=os.environ["PATH"],DISPLAY=display,QT_CODING_AGENT_DIR=str(home),XDG_RUNTIME_DIR=tmp,WGPU_BACKEND="vulkan")
        with child([binary,"--cwd",project,"--extension",extension,"--model","openrouter/test/model"],env=env,cwd=project) as app:
            ui=Desktop(d,window(display,app))
            X.XResizeWindow(d,ui.win,1320,990)
            X.XFlush(d)
            time.sleep(2)
            def click(x,y):
                ui.click(x,y)
                time.sleep(.6)
            def shot(name):
                time.sleep(.6)
                path=output/(name+".png")
                sp.run(["import","-display",display,"-window",hex(ui.win),path],check=True)
                return sp.check_output(["tesseract",path,"stdout"],stderr=sp.DEVNULL,text=True)
            def type_text(s):
                for ch in s:
                    ui.key("space" if ch==" " else ch)
                    time.sleep(.04)
            try:
                click(1036,105)
                click(1100,850)
                type_text("first")
                ui.key("Return")
                assert server.started.wait(15)
                click(170,66)
                click(57,105)
                shot("thread-b")
                click(1036,105)
                click(1100,850)
                type_text("draft b")
                text=shot("b-usable")
                assert "draft" in text, text
                server.release.set()
                time.sleep(3)
                text=shot("b-after-response")
                assert "Owner A waiting" not in text and "Owner A confirmation" not in text,text
                click(170,66)
                text=shot("threads-waiting")
                assert "Waiting" in text or "waiting" in text,text
                click(80,195)
                text=shot("a-confirm")
                assert "Owner A confirmation" in text,text
                click(515,523)
                time.sleep(2)
                text=shot("a-answered")
                if tool:
                    assert "Fixture reply" in text, text
                    deadline = time.monotonic() + 10
                    while len(server.requests) < 2 and time.monotonic() < deadline:
                        time.sleep(.1)
                    assert len(server.requests) == 2, server.requests
                    results = [m for m in server.requests[-1]["messages"] if m["role"] == "tool"]
                    assert len(results) == 1 and results[0]["tool_call_id"] == "call-owner", results
                    assert "Owner A answer true" in str(results[0]["content"]), results
                else:
                    assert "Owner A answer true" in text,text
                click(170,66)
                click(65,196)
                text=shot("b-after-answer")
                assert "draft" in text,text
                assert "Owner A answer" not in text and "Owner A waiting" not in text,text
                assert len(server.requests)==(2 if tool else 1)
            finally:
                server.release.set()
        server.shutdown()
    print("PASS",fingerprint(binary))


if __name__=="__main__":
    p=argparse.ArgumentParser()
    p.add_argument("binary",type=Path)
    p.add_argument("output",type=Path)
    p.add_argument("--tool", action="store_true")
    a=p.parse_args()
    check(a.binary.resolve(strict=True),a.output.resolve(),a.tool)
