"""Isolated Linux dirty editor / cross-project review return probe."""
import argparse
import csv
import io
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


class MixedProvider(fixture.Provider):
    def do_GET(self):
        if self.path == "/models":
            self.send_response(200)
            self.send_header("Content-Type", "application/json")
            self.end_headers()
            self.wfile.write(json.dumps({"data": [{"id": "test/model", "context_length": 32000}, {"id": "other/second", "context_length": 32000}]}).encode())
        else:
            super().do_GET()
    def do_POST(self):
        self.server.auth.append(self.headers.get("Authorization"))
        length = int(self.headers["Content-Length"])
        body = self.rfile.peek(length)[:length] if hasattr(self.rfile, "peek") else b""
        try:
            probe = json.loads(body)
            latest = next((str(m.get("content", "")) for m in reversed(probe["messages"]) if m.get("role") == "user"), "")
        except (ValueError, KeyError):
            latest = ""
        if getattr(self.server, "jobs", False) and ("Build B" in latest or "Edit Research" in latest):
            request = json.loads(self.rfile.read(length))
            self.server.calls.append(request)
            messages = request["messages"]
            prompt = next((str(m["content"]) for m in reversed(messages) if m["role"] == "user"), "")
            if messages[-1]["role"] != "tool" and "Build B" in prompt:
                tool = "bash"
                args = {"command": self.server.compiler + " Build.rs -o build-proof && ./build-proof"}
            elif messages[-1]["role"] != "tool" and "Edit Research" in prompt:
                tool = "edit"
                args = {"path": "Sources.md", "edits": [{"oldText": "Harbor evidence remains private.", "newText": "RESEARCH_REVIEW_APPLIED"}]}
            else:
                tool = None
            self.send_response(200)
            self.send_header("Content-Type", "text/event-stream")
            self.end_headers()
            def send(delta, reason=None):
                packet = {"choices": [{"index": 0, "delta": delta, "finish_reason": reason}]}
                self.wfile.write(("data: " + json.dumps(packet) + "\n\n").encode())
            if tool:
                send({"role": "assistant", "tool_calls": [{"index": 0, "type": "function", "id": "job-call", "function": {"name": tool, "arguments": json.dumps(args)}}]}, "tool_calls")
            else:
                send({"role": "assistant", "content": "Job completed."}, "stop")
            self.wfile.write(b"data: [DONE]\n\n")
        elif b"Fail probe" in body:
            self.rfile.read(length)
            self.server.calls.append(json.loads(body))
            self.send_response(503)
            self.send_header("Content-Type", "application/json")
            self.end_headers()
            self.wfile.write(b'{"error":{"message":"failed fixture"}}')
        else:
            super().do_POST()

def check(binary, output, cli=None, jobs=False):
    output.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory() as tmp, private_display(60) as (display,d), ThreadingHTTPServer(("127.0.0.1",0), MixedProvider) as server, ThreadingHTTPServer(("127.0.0.1",0), MixedProvider) as server2:
        for endpoint in (server, server2):
            endpoint.calls=[]
            endpoint.auth=[]
            threading.Thread(target=endpoint.serve_forever,daemon=True).start()
        root=Path(tmp)
        a,b,home=(root/n for n in ("project-first","project-second","qt"))
        for p in (a,b,home): p.mkdir()
        research = root / "project-research"
        research_text = b"# Sources\n\nHarbor evidence remains private.\n"
        if cli:
            research.mkdir()
            (research / "Sources.md").write_bytes(research_text)
        source=Path("target/redesign/project-first/Breakwater.md").read_bytes() + (b"\nScroll filler paragraph.\n" * 80) + b"\nLast viewport marker.\n"
        (a/"Breakwater.md").write_bytes(source)
        (b/"B.rs").write_text("before\noldB\nafter\n")
        if jobs:
            (b/"Build.rs").write_text('fn main() { println!("LOCAL_BUILD_OK"); }\n')
            compiler = Path(sp.check_output(["rustc", "--print", "sysroot"], text=True).strip()) / "bin/rustc"
            assert compiler.is_file() and " " not in str(compiler)
            server.jobs = True
            server.compiler = str(compiler)
        original=(b/"B.rs").read_bytes()
        (home/"projects.json").write_text(json.dumps({"projects":[{"path":str(p)} for p in ((a,b,research) if cli else (a,b))]}))
        (home/"models.json").write_text(json.dumps({"providers":{"openrouter":{"apiKey":"dummy-first","baseUrl":f"http://127.0.0.1:{server.server_port}"}, "localfixture":{"apiKey":"dummy-second", "baseUrl":f"http://127.0.0.1:{server2.server_port}", "api":"openai-completions", "models":[{"id":"other/second", "contextWindow":32000}]}}}))
        (home/"settings.json").write_text(json.dumps({"defaultProvider":"openrouter","defaultModel":"test/model","retry":{"enabled":False}}))
        env=dict(HOME=tmp,PATH=os.environ["PATH"],DISPLAY=display,QT_CODING_AGENT_DIR=str(home),XDG_RUNTIME_DIR=tmp,WGPU_BACKEND="vulkan")
        if cli:
            def workbench(*args):
                return sp.check_output([cli, "workbench", *map(str, args)], cwd=research, env=env, text=True).strip()
            package = root / "research.wspkg"
            pin = workbench("pack", Path("examples/workbenches/research").resolve(), package)
            workbench("install", package, pin)
            workbench("enable", pin)
            workbench("activate", pin, "reference.ui")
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
            if jobs:
                click(1100,850)
                type_text("Build B")
                ui.key("Return")
                time.sleep(2)
                shot("build-review")
                pending_text = sp.check_output(["tesseract", output/"build-review.png", "stdout", "--psm", "11"], stderr=sp.DEVNULL, text=True).lower()
                assert "needs review" in pending_text and "approve" in pending_text, pending_text
                assert not (b/"build-proof").exists()
                tsv = sp.check_output(["tesseract", output/"build-review.png", "stdout", "--psm", "11", "tsv"], stderr=sp.DEVNULL, text=True)
                approve = next(r for r in csv.DictReader(io.StringIO(tsv), delimiter="\t") if r["text"].lower() == "approve")
                click(int(approve["left"]) + int(approve["width"])//2, int(approve["top"]) + int(approve["height"])//2)
                for _ in range(100):
                    if (b/"build-proof").is_file(): break
                    time.sleep(.2)
                assert (b/"build-proof").is_file(), "Approved Rust build did not complete"
                assert sp.check_output([b/"build-proof"], text=True).strip() == "LOCAL_BUILD_OK"
                shot("build-complete")
                complete_text = sp.check_output(["tesseract", output/"build-complete.png", "stdout", "--psm", "11"], stderr=sp.DEVNULL, text=True).lower()
                assert "review requested" in complete_text and "local_build_ok" in complete_text, complete_text
                assert "needs review" not in complete_text and "pending approval" not in complete_text, complete_text
            click(1100,850)
            type_text("Edit B")
            ui.key("Return")
            for _ in range(100):
                if len(server.calls)>=2: break
                time.sleep(.2)
            assert len(server.calls)>=2
            assert (b/"B.rs").read_bytes()==original
            palette("first")
            click(560,975)
            type_text("other/second")
            shot("model-search")
            ui.key("Return")
            time.sleep(.8)
            shot("selected-model")
            click(1034,106)
            click(1100,850)
            type_text("Fail probe")
            ui.key("Return")
            for _ in range(100):
                if server2.calls: break
                time.sleep(.2)
            time.sleep(2)
            shot("failed")
            click(1100,850)
            type_text("composer draft")
            shot("composer-draft")
            palette("Breakwater.md")
            click(500,220)
            ui.key("End", "Control_L")
            shot("before-peek")
            click(195,975)
            shot("attention")
            ui.key("F4")
            shot("next-one")
            ui.key("F4")
            shot("next-two")
            ui.key("F4")
            shot("next-review")
            click(152,295)
            time.sleep(1)
            shot("jumped")
            ui.key("Left", "Alt_L")
            time.sleep(1)
            shot("returned")
            click(1037,105)
            shot("returned-chat")
            count_image = sp.check_output(["convert", output/"attention.png", "-crop", "104x28+155+960", "+repage", "-resize", "300%", "png:-"])
            count = sp.check_output(["tesseract", "stdin", "stdout", "--psm", "7"], input=count_image, stderr=sp.DEVNULL).decode().lower()
            assert "2 attention" in count, count
            edits = [c for c in server.calls if any("Edit B" in str(m.get("content", "")) for m in c["messages"])]
            failures = [c for c in server2.calls if any("Fail probe" in str(m.get("content", "")) for m in c["messages"])]
            assert edits and all(c["model"] == "test/model" for c in edits), edits
            assert failures and all(c["model"] == "other/second" for c in failures), failures
            assert all(value == "Bearer dummy-first" for value in server.auth), server.auth
            assert all(value == "Bearer dummy-second" for value in server2.auth), server2.auth
            builds = [c for c in server.calls if "Build B" in next((str(m.get("content", "")) for m in reversed(c["messages"]) if m.get("role") == "user"), "")] if jobs else []
            assert len(server.calls) == len(edits) + len(builds) and len(server2.calls) == len(failures), "cross-provider request"
            print("POST MODELS", [c["model"] for c in server.calls], [c["model"] for c in server2.calls])
            for name, expected in [("attention", ("project-second", "fail probe", "failed", "review")), ("next-one", ("project-second", "review")), ("next-two", ("project-first", "failed")), ("returned", ("breakwater", "last viewport marker")), ("before-peek", ("last viewport marker",)), ("returned-chat", ("composer draft", "other/second")), ("jumped", ("test/model", "project-second"))]:
                text = sp.check_output(["tesseract", output/(name+".png"), "stdout", "--psm", "11"], stderr=sp.DEVNULL, text=True).lower()
                assert all(word in text for word in expected), (name, expected, text)
            if cli:
                palette("project-research")
                shot("research-project")
                palette("Sources.md")
                shot("research-file")
                ui.key("Escape")
                click(1260, 25)
                shot("research-layout-menu")
                click(1235, 194)
                shot("research-reference")
                click(1260,25)
                click(1240,50)
                shot("research-panels")
                click(1090, 585)
                shot("research-source-reference")
                click(495,265)
                ui.key("Home", "Control_L")
                ui.key("Right", "Shift_L")
                selected = copy_selection()
                print("RESEARCH SELECTION", repr(selected))
                shot("research-selected")
                click(406,606)
                shot("research-pinned")
                ui.key("F10")
                shot("research-focus")
                ui.key("Escape")
                shot("research-return")
                returned_selection = copy_selection()
                print("RESEARCH RETURN", repr(returned_selection))
                if jobs:
                    click(409,566)
                    click(455,606)
                    shot("research-chat")
                    click(500,850)
                    type_text("Edit Research")
                    ui.key("Return")
                    for _ in range(100):
                        if any("Edit Research" in str(c.get("messages", [])) for c in server.calls): break
                        time.sleep(.2)
                    time.sleep(2)
                    shot("research-approval")
                    approval = sp.check_output(["tesseract", output/"research-approval.png", "stdout", "--psm", "11"], stderr=sp.DEVNULL, text=True).lower()
                    assert all(word in approval for word in ("sources.md", "approve", "reject", "3 attention")), approval
                    requests = [c for c in server.calls if "Edit Research" in next((str(m.get("content", "")) for m in reversed(c["messages"]) if m.get("role") == "user"), "")]
                    assert requests and all(c["model"] == "test/model" for c in requests)
                    assert all(value == "Bearer dummy-first" for value in server.auth)
                    assert (research / "Sources.md").read_bytes() == research_text
                    assert (b / "B.rs").read_bytes() == original
                    assert (b / "build-proof").is_file()
                    click(560, 566)  # Restore the registered reference tab for restart.
                    shot("research-three-attention")
                assert selected == b"S", selected
                assert (research / "Sources.md").read_bytes() == research_text
                assert (a / "Breakwater.md").read_bytes() == source
                assert (b / "B.rs").read_bytes() == original
        if cli:
            with launch() as app:
                attach(app)
                palette("project-research")
                shot("research-restarted")
                restored = sp.check_output(["tesseract", output/"research-restarted.png", "stdout", "--psm", "11"], stderr=sp.DEVNULL, text=True).lower()
                count = "3 attention" if jobs else "2 attention"
                assert all(word in restored for word in ("source reference", "evidence (1)", count)), restored
                assert (research / "Sources.md").read_bytes() == research_text
            workbench("revoke", "example.research.workbench")
            with launch() as app:
                attach(app)
                palette("project-research")
                shot("research-revoked")
                revoked = sp.check_output(["tesseract", output/"research-revoked.png", "stdout", "--psm", "11"], stderr=sp.DEVNULL, text=True).lower()
                assert all(word in revoked for word in ("view unavailable", count, "sources.md")), revoked
                assert (research / "Sources.md").read_bytes() == research_text
                assert (a / "Breakwater.md").read_bytes() == source
                assert (b / "B.rs").read_bytes() == original
            assert returned_selection == selected, (selected, returned_selection)
        server.shutdown()
        server2.shutdown()
    print("Probe finished",fingerprint(binary))

if __name__=="__main__":
    p=argparse.ArgumentParser()
    p.add_argument("binary",type=Path)
    p.add_argument("output",type=Path)
    p.add_argument("--research", type=Path, metavar="CLI", help="Exercise a third project with the Research package")
    p.add_argument("--jobs", action="store_true", help="Exercise a Rust build and Research approval")
    args=p.parse_args()
    if args.jobs and not args.research: p.error("--jobs requires --research")
    check(args.binary.resolve(strict=True),args.output.resolve(), args.research.resolve(strict=True) if args.research else None, args.jobs)
