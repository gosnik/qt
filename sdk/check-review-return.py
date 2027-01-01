"""Isolated Linux dirty editor / cross-project review return probe."""
import argparse
import importlib.util
import json
import os
from pathlib import Path
import subprocess as sp
import sys
import tempfile
import threading
import time
from http.server import ThreadingHTTPServer
from qt_xvfb import Desktop, X, XT, child, fingerprint, private_display, window

spec = importlib.util.spec_from_file_location("fixture", Path(__file__).with_name("check-tool-review.py"))
fixture = importlib.util.module_from_spec(spec)
spec.loader.exec_module(fixture)


def check(binary, output):
    output.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory() as tmp, private_display(60) as (display,d), ThreadingHTTPServer(("127.0.0.1",0), fixture.Provider) as server:
        server.calls=[]
        threading.Thread(target=server.serve_forever,daemon=True).start()
        root=Path(tmp)
        a,b,home=(root/n for n in ("project-first","project-second","qt"))
        for p in (a,b,home): p.mkdir()
        source=Path("target/redesign/project-first/Breakwater.md").read_bytes()
        (a/"Breakwater.md").write_bytes(source)
        (b/"B.rs").write_text("before\noldB\nafter\n")
        original=(b/"B.rs").read_bytes()
        (home/"projects.json").write_text(json.dumps({"projects":[{"path":str(p)} for p in (a,b)]}))
        (home/"models.json").write_text(json.dumps({"providers":{"openrouter":{"apiKey":"fixture","baseUrl":f"http://127.0.0.1:{server.server_port}"}}}))
        (home/"settings.json").write_text(json.dumps({"defaultProvider":"openrouter","defaultModel":"test/model","retry":{"enabled":False}}))
        env=dict(HOME=tmp,PATH=os.environ["PATH"],DISPLAY=display,QT_CODING_AGENT_DIR=str(home),XDG_RUNTIME_DIR=tmp,WGPU_BACKEND="vulkan")
        ui=None
        def shot(name):
            time.sleep(.6)
            sp.run(["import","-display",display,"-window",hex(ui.win),output/(name+".png")],check=True)
        def attach(app):
            nonlocal ui
            ui=Desktop(d,window(display,app))
            X.XResizeWindow(d,ui.win,1320,990)
            X.XFlush(d)
            time.sleep(1.5)
        def click(x,y):
            ui.click(x,y)
            time.sleep(.5)
        def type_text(s):
            for ch in s:
                ui.key(ch.lower() if ch.isupper() else {" ":"space",".":"period","-":"minus","/":"slash"}.get(ch,ch),"Shift_L" if ch.isupper() else None)
                time.sleep(.03)
        def copy_selection():
            owner=sp.Popen([sys.executable,"-c","import tkinter as t; r=t.Tk(); r.withdraw(); r.clipboard_clear(); r.clipboard_append('sentinel'); r.update(); r.after(5000,r.destroy); r.mainloop()"],env=env)
            time.sleep(.4)
            code=X.XKeysymToKeycode(d,X.XStringToKeysym(b"Control_L"))
            XT.XTestFakeKeyEvent(d,code,1,0)
            X.XFlush(d)
            time.sleep(.12)
            ui.key("c")
            time.sleep(.23)
            XT.XTestFakeKeyEvent(d,code,0,0)
            X.XFlush(d)
            time.sleep(.35)
            try:
                return sp.check_output([sys.executable,"-c","import tkinter as t,sys; r=t.Tk(); r.withdraw(); sys.stdout.buffer.write(r.clipboard_get().encode())"],env=env)
            finally:
                owner.terminate()
                owner.wait()
        def launch():
            return child([binary,"--cwd",a,"--no-extensions","--queue-mutations","--model","openrouter/test/model"],env=env,cwd=a)
        def palette(s):
            ui.key("k","Control_L")
            time.sleep(.6)
            type_text(s)
            ui.key("Return")
            time.sleep(1)
        with launch() as app:
            attach(app)
            palette("second")
            click(1034,106)
            click(1100,850)
            type_text("Edit B")
            ui.key("Return")
            for _ in range(100):
                if len(server.calls)>=2: break
                time.sleep(.2)
            assert len(server.calls)>=2
            assert (b/"B.rs").read_bytes()==original
            palette("first")
            palette("Breakwater.md")
            click(370,925)
            shot("view-menu")
            click(402,899)
            ui.key("Escape")
            click(625,152)
            click(500,215)
            ui.key("Home","Control_L")
            ui.key("x")
            ui.key("Home","Control_L")
            ui.key("Right","Shift_L")
            shot("selection-debug")
            assert copy_selection()==b"x"
            shot("selected-draft")
            click(1058,66)
            click(195,975)
            click(226,110)
            shot("peek")
            click(165,265)
            time.sleep(.8)
            shot("review")
            assert "B.rs" in sp.check_output(["tesseract",output/"review.png","stdout"],stderr=sp.DEVNULL,text=True)
            click(1050,489)
            time.sleep(1)
            assert (b/"B.rs").read_bytes()==original
            ui.key("Left","Alt_L")
            time.sleep(1)
            shot("returned-draft")
            assert (a/"Breakwater.md").read_bytes()==source, "Autosave changed disk"
            assert copy_selection()==b"x", "Selection not restored after Back"
            # Queue a second request, return to the draft, and interrupt.
            palette("second")
            click(1034,106)
            click(1100,850)
            type_text("Edit B")
            ui.key("Return")
            for _ in range(100):
                if len(server.calls)>=4: break
                time.sleep(.2)
            assert len(server.calls)>=4
            ui.key("Left","Alt_L")
            time.sleep(1)
            shot("before-restart")
        calls=len(server.calls)
        with launch() as app:
            attach(app)
            shot("restarted")
            ui.key("2","Control_L")
            time.sleep(1)
            shot("restart-focused")
            copied = copy_selection()
            assert copied==b"x", f"Original selection not recovered: {copied!r}"
            click(1058,66)
            click(195,975)
            shot("restart-activity")
            activity=sp.check_output(["tesseract",output/"restart-activity.png","stdout"],stderr=sp.DEVNULL,text=True)
            assert "Interrupted review" in activity
            click(226,110)
            shot("restart-peek")
            click(438,34)
            ui.key("Escape")
            time.sleep(1)
            ui.key("Escape")
            time.sleep(1)
            ui.key("2","Control_L")
            time.sleep(1)
            shot("restart-return")
            assert copy_selection()==b"x", "Recovered selection differs"
            assert len(server.calls)==calls
            assert (a/"Breakwater.md").read_bytes()==source
            assert (b/"B.rs").read_bytes()==original
        server.shutdown()
    print("Probe finished",fingerprint(binary))

if __name__=="__main__":
    p=argparse.ArgumentParser()
    p.add_argument("binary",type=Path)
    p.add_argument("output",type=Path)
    args=p.parse_args()
    check(args.binary.resolve(strict=True),args.output.resolve())
