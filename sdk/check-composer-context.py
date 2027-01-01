"""Isolated composer context/attachment regression for P3."""
import base64, json, os, subprocess as sp, sys, threading, time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from qt_xvfb import Desktop, X, XT, child, private_display, window

class Model(BaseHTTPRequestHandler):
    requests = []
    def do_GET(self):
        body = json.dumps({'data': [{'id': 'test/model', 'context_length': 32000, 'architecture': {'input_modalities':['text','image']}}]}).encode()
        self.send_response(200); self.send_header('Content-Type', 'application/json'); self.end_headers(); self.wfile.write(body)
    def do_POST(self):
        n = int(self.headers.get('Content-Length', 0)); Model.requests.append(json.loads(self.rfile.read(n)))
        body = b'data: {"choices":[{"delta":{"content":"ok"}}]}\n\ndata: [DONE]\n\n'
        self.send_response(200); self.send_header('Content-Type', 'text/event-stream'); self.end_headers(); self.wfile.write(body)

def png():
    return base64.b64decode('iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=')

binary = Path(sys.argv[1]).resolve(); out = Path(sys.argv[2]).resolve(); out.mkdir(parents=True, exist_ok=True)
with private_display(60) as (display, d), ThreadingHTTPServer(('127.0.0.1', 0), Model) as server:
    threading.Thread(target=server.serve_forever, daemon=True).start(); root = out / 'home'; home = root / 'qt'; project = root / 'project-first'; home.mkdir(parents=True, exist_ok=True); project.mkdir(parents=True, exist_ok=True)
    source = 'alpha\nDISK_ONLY\n@mention\nomega\n'; path = project / 'Chapter.rs'; path.write_text(source)
    base = f'http://127.0.0.1:{server.server_port}'
    (home / 'models.json').write_text(json.dumps({'providers': {'openrouter': {'apiKey': 'dummy', 'baseUrl': base}}}))
    (home / 'openrouter_models.json').write_text(json.dumps({'timestamp': int(time.time()), 'models': [{'id': 'test/model', 'metadata': {'baseUrl': base, 'vision':True}}]}))
    (home / 'settings.json').write_text(json.dumps({'defaultProvider': 'openrouter', 'defaultModel': 'test/model'}))
    env = dict(PATH=os.environ['PATH'], HOME=str(root), QT_CODING_AGENT_DIR=str(home), XDG_RUNTIME_DIR=str(root), DISPLAY=display, WGPU_BACKEND='vulkan'); env.pop('WAYLAND_DISPLAY', None)
    args = [str(binary), '--cwd', str(project), '--no-extensions', '--model', 'openrouter/test/model']
    with child(args, env=env, cwd=root) as app:
        ui = Desktop(d, window(display, app))
        def screenshot(name):
            time.sleep(.5)
            sp.run(['import', '-display', display, '-window', hex(ui.win), str(out / name)], check=True)
        def click(x, y):
            ui.click(x, y)
            time.sleep(.25)
        def chord(modifier, key):
            code = X.XKeysymToKeycode(d, X.XStringToKeysym(modifier.encode()))
            XT.XTestFakeKeyEvent(d, code, 1, 0)
            X.XFlush(d)
            time.sleep(.12)
            ui.key(key)
            time.sleep(.24)
            XT.XTestFakeKeyEvent(d, code, 0, 0)
            X.XFlush(d)
            time.sleep(.12)
        time.sleep(1)
        click(1036, 105)
        click(69, 216)
        time.sleep(.65)
        click(350, 228)
        ui.key("End")
        time.sleep(.12)
        ui.key("Return")
        time.sleep(.15)
        copy = """import tkinter as t
r=t.Tk()
r.withdraw()
r.clipboard_clear()
r.clipboard_append("UNSAVED_MARKER @mention")
r.update()
print("ready",flush=True)
r.mainloop()"""
        with child([sys.executable, "-c", copy], env=env, stdout=sp.PIPE) as owner:
            assert owner.stdout.readline().strip() == b"ready"
            chord("Control_L", "v")
            time.sleep(.5)
        chord("Shift_L", "Home")
        time.sleep(.3)
        for y in [176, 200]:
            click(1138, 146)
            click(1150, y)
        clip = """import gi,sys; gi.require_version('Gtk','3.0'); gi.require_version('Gdk','3.0'); gi.require_version('GdkPixbuf','2.0'); from gi.repository import Gtk,Gdk,GdkPixbuf; l=GdkPixbuf.PixbufLoader(); l.write(sys.stdin.buffer.read()); l.close(); c=Gtk.Clipboard.get(Gdk.SELECTION_CLIPBOARD); c.set_image(l.get_pixbuf()); c.store(); Gtk.main()"""
        with child(["/usr/bin/python3", "-c", clip], stdin=sp.PIPE, env=env) as owner:
            owner.stdin.write(png())
            owner.stdin.close()
            time.sleep(.6)
            click(1138, 146)
            click(1150, 224)
            time.sleep(.8)
        click(980, 705)
        screenshot("attachments.png")
        click(1009, 738)
        click(1022, 754)
        for key in "explain":
            ui.key(key)
            time.sleep(.08)
        ui.key("Return")
        time.sleep(2)
        screenshot("sent.png")
    (out / "requests.json").write_text(json.dumps(Model.requests, indent=2))
    assert len(Model.requests) == 1
    content = Model.requests[0]["messages"][-1]["content"]
    assert [b["text"] for b in content if b["type"] == "text"] == [
        "explain\n\nSelection · Chapter.rs\nUNSAVED_MARKER @mention"]
    urls = [b["image_url"]["url"] for b in content if b["type"] == "image_url"]
    assert len(urls) == 1 and urls[0].startswith("data:image/png;base64,")
    assert "DISK_ONLY" not in json.dumps(Model.requests)
    assert source == path.read_text()
    print("One POST with only the live selection and clipboard PNG. Disk unchanged.")
