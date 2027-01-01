"""Cross-project live thread attachment on an isolated Xvfb display."""
import argparse
import json
import os
from pathlib import Path
from http.server import BaseHTTPRequestHandler
import subprocess as sp
import tempfile
import threading
import time
from http.server import ThreadingHTTPServer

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
        try:
            self.wfile.write(b'data: {"choices":[{"index":0,"delta":{"role":"assistant","content":"Partial beacon"}}]}\n\n')
            self.wfile.flush()
            self.server.release.wait(60)
            self.wfile.write(b'data: {"choices":[{"index":0,"delta":{"content":" complete beacon"},"finish_reason":"stop"}]}\n\ndata: [DONE]\n\n')
            self.wfile.flush()
        except (BrokenPipeError,ConnectionResetError):
            pass



def check(binary,out):
    out.mkdir(parents=True,exist_ok=True)
    with tempfile.TemporaryDirectory() as tmp, private_display(60) as (display,d), ThreadingHTTPServer(("127.0.0.1",0),Provider) as server:
        server.requests=[]
        server.release=threading.Event()
        threading.Thread(target=server.serve_forever,daemon=True).start()
        root=Path(tmp)
        home,a,b=(root/n for n in ("agent","project-first","project-second"))
        for p in (home,a,b): p.mkdir()
        (home/"projects.json").write_text(json.dumps({"projects":[{"path":str(p)} for p in (a,b)]}))
        (home/"models.json").write_text(json.dumps({"providers":{"openrouter":{"apiKey":"fixture","baseUrl":f"http://127.0.0.1:{server.server_port}"}}}))
        (home/"settings.json").write_text(json.dumps({"defaultProvider":"openrouter","defaultModel":"test/model"}))
        env=dict(HOME=tmp,PATH=os.environ["PATH"],DISPLAY=display,QT_CODING_AGENT_DIR=str(home),XDG_RUNTIME_DIR=tmp,WGPU_BACKEND="vulkan")
        try:
            with child([binary,"--cwd",a,"--no-extensions","--model","openrouter/test/model","STREAMING-MARKER"],env=env,cwd=a) as app:
                ui=Desktop(d,window(display,app))
                X.XResizeWindow(d,ui.win,1320,990)
                X.XFlush(d)
                time.sleep(2)
                def click(x,y):
                    ui.click(x,y)
                    time.sleep(.7)
                def shot(name):
                    time.sleep(.7)
                    path=out/(name+".png")
                    sp.run(["import","-display",display,"-window",hex(ui.win),path],check=True)
                    return sp.check_output(["tesseract",path,"stdout"],stderr=sp.DEVNULL,text=True)
                for _ in range(100):
                    if server.requests: break
                    time.sleep(.2)
                assert len(server.requests)==1
                click(170,66)
                click(160,22)
                shot("project-menu")
                click(196,217)
                shot("project-b")
                click(170,66)
                text=shot("active-in-b")
                assert "Active" in text and "STREAMING" in text,text
                click(90,205)
                click(1036,105)
                text=shot("reattached-a")
                assert "Partial beacon" in text,text
                click(160,22)
                click(196,217)
                shot("back-b")
                server.release.set()
                time.sleep(2)
                click(60,226)
                text=shot("unread-in-b")
                click(90,285)
                click(1036,105)
                text=shot("complete-a")
                assert "complete beacon" in text and len(server.requests)==1,text
        finally:
            server.release.set()
            server.shutdown()
    print("PASS",fingerprint(binary))


if __name__=="__main__":
    p=argparse.ArgumentParser()
    p.add_argument("binary",type=Path)
    p.add_argument("output",type=Path)
    args=p.parse_args()
    check(args.binary.resolve(strict=True),args.output.resolve())
