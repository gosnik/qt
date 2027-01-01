"""Exercise the local model backend through the real CLI and a loopback worker."""
import argparse
import base64
import json
import os
from pathlib import Path
import struct
import subprocess
import tempfile
import threading
import zlib
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer


def png():
    def chunk(tag,data):
        return struct.pack(">I",len(data))+tag+data+struct.pack(">I",zlib.crc32(tag+data))
    return (b"\x89PNG\r\n\x1a\n"+chunk(b"IHDR",struct.pack(">IIBBBBB",2,2,8,2,0,0,0))
            +chunk(b"IDAT",zlib.compress((b"\0"+b"\x33\x88\xcc"*2)*2))+chunk(b"IEND",b""))


class Worker(BaseHTTPRequestHandler):
    def log_message(self,*_args):
        pass

    def do_GET(self):
        self.server.probes.append(self.path)
        self.send_response(200 if self.path == "/v1/models" else 404)
        self.send_header("Content-Type","application/json")
        self.end_headers()
        self.wfile.write(b'{"data":[{"id":"klein-upstream"}]}')

    def do_POST(self):
        self.server.requests.append((self.path,json.loads(self.rfile.read(int(self.headers["Content-Length"])))))
        data=json.dumps({"data":[{"b64_json":base64.b64encode(png()).decode()}]}).encode()
        self.send_response(200)
        self.send_header("Content-Type","application/json")
        self.send_header("Content-Length",str(len(data)))
        self.end_headers()
        self.wfile.write(data)


def check(binary,out):
    out.mkdir(parents=True,exist_ok=True)
    with tempfile.TemporaryDirectory() as tmp, ThreadingHTTPServer(("127.0.0.1",0),Worker) as server:
        server.requests=[]
        server.probes=[]
        threading.Thread(target=server.serve_forever,daemon=True).start()
        root=Path(tmp)
        home,project=root/"agent",root/"project"
        home.mkdir()
        project.mkdir()
        settings={"localModels":{"workers":[{"id":"image","kind":"attach",
            "baseUrl":f"http://127.0.0.1:{server.server_port}",
            "paths":["/v1/images/generations"],
            "models":[{"id":"flux3-klein","upstream":"klein-upstream","output":["image"]}]}]}}
        (home/"settings.json").write_text(json.dumps(settings))
        env=dict(HOME=tmp,PATH=os.environ["PATH"],QT_CODING_AGENT_DIR=str(home),PI_OFFLINE="1")
        try:
            run=subprocess.run([binary,"--no-extensions","--no-memory","--no-session","--no-tools",
                "--model","local/flux3-klein","--mode","json","-p","A blue square"],
                cwd=project,env=env,capture_output=True,text=True,timeout=60)
            (out/"stdout.jsonl").write_text(run.stdout)
            (out/"stderr.log").write_text(run.stderr)
            assert run.returncode==0,(run.returncode,run.stderr,run.stdout)
            assert len(server.requests)==1,server.requests
            assert "/v1/models" in server.probes,server.probes
            path,body=server.requests[0]
            assert path=="/v1/images/generations",path
            assert body["model"]=="klein-upstream" and body["prompt"]=="A blue square",body
            def images(obj):
                if isinstance(obj,dict):
                    if obj.get("type")=="image" and isinstance(obj.get("data"),str):
                        yield base64.b64decode(obj["data"])
                    for v in obj.values():
                        yield from images(v)
                elif isinstance(obj,list):
                    for v in obj:
                        yield from images(v)
            events=[json.loads(line) for line in run.stdout.splitlines() if line.strip()]
            decoded=list(images(events))
            assert png() in decoded,(len(decoded),events)
            (out/"generated.png").write_bytes(png())
            (out/"request.json").write_text(json.dumps({"path":path,"body":body},indent=2))
        finally:
            server.shutdown()
    print("Local image worker passed")


if __name__=="__main__":
    p=argparse.ArgumentParser()
    p.add_argument("binary",type=Path)
    p.add_argument("output",type=Path)
    a=p.parse_args()
    check(a.binary.resolve(strict=True),a.output.resolve())
