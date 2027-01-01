"""Check reasoning-only output limits and hidden-thinking preference on private Xvfb."""
import argparse
import json
import os
from pathlib import Path
import subprocess as sp
import tempfile
import threading
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

from qt_xvfb import Desktop, X, child, fingerprint, private_display, window


class Provider(BaseHTTPRequestHandler):
    def do_GET(self):
        self.send_response(200)
        self.send_header("Content-Type","application/json")
        self.end_headers()
        self.wfile.write(b'{"data":[{"id":"test/model","context_length":32000}]}')

    def do_POST(self):
        self.server.requests.append(json.loads(self.rfile.read(int(self.headers["Content-Length"]))))
        self.send_response(200)
        self.send_header("Content-Type","text/event-stream")
        self.end_headers()
        for delta,reason in [({"role":"assistant","reasoning_content":"Private reasoning beacon"},None),({},"length")]:
            payload={"choices":[{"index":0,"delta":delta,"finish_reason":reason}]}
            self.wfile.write(("data: "+json.dumps(payload)+"\n\n").encode())
        self.wfile.write(b"data: [DONE]\n\n")


def check(binary,out):
    out.mkdir(parents=True,exist_ok=True)
    with tempfile.TemporaryDirectory() as tmp, private_display(60) as (display,d), ThreadingHTTPServer(("127.0.0.1",0),Provider) as server:
        server.requests=[]
        threading.Thread(target=server.serve_forever,daemon=True).start()
        root=Path(tmp)
        project=root/"project-first"
        project.mkdir()
        for hidden in (False,True):
            home=root/("hidden" if hidden else "visible")
            home.mkdir()
            (home/"models.json").write_text(json.dumps({"providers":{"openrouter":{"apiKey":"fixture","baseUrl":f"http://127.0.0.1:{server.server_port}"}}}))
            (home/"settings.json").write_text(json.dumps({"defaultProvider":"openrouter","defaultModel":"test/model","hideThinkingBlock":hidden,"retry":{"enabled":False}}))
            env=dict(HOME=tmp,PATH=os.environ["PATH"],DISPLAY=display,QT_CODING_AGENT_DIR=str(home),XDG_RUNTIME_DIR=tmp,WGPU_BACKEND="vulkan")
            before=len(server.requests)
            with child([binary,"--cwd",project,"--no-extensions","--model","openrouter/test/model","LIMIT-MARKER"],env=env,cwd=project) as app:
                ui=Desktop(d,window(display,app))
                X.XResizeWindow(d,ui.win,1320,990)
                X.XFlush(d)
                deadline=time.monotonic()+30
                text=""
                while time.monotonic()<deadline:
                    time.sleep(1)
                    path=out/(("hidden" if hidden else "visible")+".png")
                    sp.run(["import","-display",display,"-window",hex(ui.win),path],check=True)
                    text=sp.check_output(["tesseract",path,"stdout"],stderr=sp.DEVNULL,text=True)
                    if "output token limit" in text: break
                assert len(server.requests)-before==3, len(server.requests)-before
                assert text.count("output token limit")==1 and "thinking level" in text,text
                assert ("Private reasoning beacon" in text) != hidden,text
            sessions = [
                p for p in (home/"sessions").rglob("*.jsonl")
                if "LIMIT-MARKER" in p.read_text(errors="replace")
            ]
            assert len(sessions) == 1, sessions
            count = len(server.requests)
            with child([binary,"--cwd",project,"--no-extensions","--model","openrouter/test/model",
                        "--session",sessions[0]],env=env,cwd=project) as app:
                ui=Desktop(d,window(display,app))
                X.XResizeWindow(d,ui.win,1320,990)
                X.XFlush(d)
                time.sleep(2)
                ui.click(1036,105)
                time.sleep(1)
                path=out/(("hidden" if hidden else "visible")+"-reopened.png")
                sp.run(["import","-display",display,"-window",hex(ui.win),path],check=True)
                text=sp.check_output(["tesseract",path,"stdout"],stderr=sp.DEVNULL,text=True)
                assert text.count("output token limit")==1 and "thinking level" in text,text
                assert ("Private reasoning beacon" in text) != hidden,text
                assert len(server.requests)==count
        server.shutdown()
    print("PASS",fingerprint(binary))


if __name__=="__main__":
    p=argparse.ArgumentParser()
    p.add_argument("binary",type=Path)
    p.add_argument("output",type=Path)
    a=p.parse_args()
    check(a.binary.resolve(strict=True),a.output.resolve())
