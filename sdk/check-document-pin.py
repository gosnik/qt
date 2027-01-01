"""Verify document context pin persistence on a private Xvfb desktop."""
import argparse
import csv
import io
import json
import os
from pathlib import Path
import subprocess
import tempfile
import time
from qt_xvfb import Desktop, child, fingerprint, private_display, window


def check(binary, output):
    output.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="qt-pin-") as tmp, private_display(60) as (display, d):
        root=Path(tmp); home=root/"agent"; project=root/"project-first"
        home.mkdir(); project.mkdir()
        a=project/"Harbor.md"; b=project/"Beacon.md"
        a.write_text("# Harbor\n\nFirst document.\n"); b.write_text("# Beacon\n\nSecond document.\n")
        originals={p:p.read_bytes() for p in (a,b)}
        env=dict(HOME=tmp,PATH=os.environ["PATH"],DISPLAY=display,QT_CODING_AGENT_DIR=str(home),XDG_RUNTIME_DIR=tmp,WGPU_BACKEND="vulkan",PI_OFFLINE="1")
        def shot(ui,name):
            time.sleep(1); path=output/(name+".png")
            subprocess.run(["import","-display",display,"-window",hex(ui.win),str(path)],check=True)
            return path
        def words(path):
            result=subprocess.check_output(["tesseract",path,"stdout","--psm","11","tsv"],stderr=subprocess.DEVNULL,text=True)
            return [row for row in csv.DictReader(io.StringIO(result),delimiter="\t") if row["text"].strip()]
        def click(ui,path,label,low,high):
            target="".join(c for c in label.lower() if c.isalnum())
            matches=[r for r in words(path) if low <= int(r["left"]) < high and "".join(c for c in r["text"].lower() if c.isalnum()) == target]
            assert matches,(label,path)
            r=matches[0]; ui.click(int(r["left"])+int(r["width"])//2,int(r["top"])+int(r["height"])//2); time.sleep(.5)
        def context(path):
            return " ".join(r["text"].lower() for r in words(path) if int(r["left"])>900)
        def close(ui):
            ui.key("F4","Alt_L"); time.sleep(2)
        def layout():
            files=list((home/"layouts"/"egui").glob("*.json")); assert len(files)==1,files
            return json.loads(files[0].read_text())
        def pin_value(value):
            if isinstance(value,dict):
                if "document_pin" in value: return value["document_pin"]
                for item in value.values():
                    found=pin_value(item)
                    if found is not None: return found
            elif isinstance(value,list):
                for item in value:
                    found=pin_value(item)
                    if found is not None: return found
            return None
        args=[binary,"--cwd",project,"--no-extensions"]
        with child(args,env=env,cwd=project) as app:
            ui=Desktop(d,window(display,app)); time.sleep(1)
            click(ui,shot(ui,"initial"),"Harbor.md",0,270)
            click(ui,shot(ui,"harbor"),"Pin",900,1320)
            click(ui,shot(ui,"pinned"),"Beacon.md",0,270)
            ctx=context(shot(ui,"beacon-pinned")); assert "pinned" in ctx and "harbor.md" in ctx,ctx
            close(ui)
        saved=layout(); pin=pin_value(saved)
        assert pin == "Harbor.md",pin
        assert str(project) not in json.dumps(pin) and "selection" not in json.dumps(pin).lower(),pin
        (output/"layout-pinned.json").write_text(json.dumps(saved,indent=2))
        with child([*args, "--no-session"],env=env,cwd=project) as app:
            ui=Desktop(d,window(display,app)); time.sleep(2)
            initial=shot(ui,"no-session-initial")
            assert "pinned" not in context(initial), context(initial)
            ui.click(335,295)
            click(ui,shot(ui,"no-session-beacon"),"Pin",900,1320)
            assert "beacon.md" in context(shot(ui,"no-session-pinned"))
            close(ui)
        assert pin_value(layout()) == "Harbor.md", "no-session replaced the existing pin"
        with child(args,env=env,cwd=project) as app:
            ui=Desktop(d,window(display,app)); time.sleep(2)
            restored=shot(ui,"restored"); ctx=context(restored)
            assert "pinned" in ctx and "harbor.md" in ctx,ctx
            central=" ".join(r["text"].lower() for r in words(restored) if 270 <= int(r["left"]) < 900)
            assert "beacon.md" in central and "second document" in central,central
            ui.click(1158,106); time.sleep(.5)
            ctx=context(shot(ui,"unpinned")); assert "beacon.md" in ctx and "pinned" not in ctx,ctx
            close(ui)
        saved=layout(); assert pin_value(saved) is None,pin_value(saved)
        (output/"layout-unpinned.json").write_text(json.dumps(saved,indent=2))
        with child(args,env=env,cwd=project) as app:
            ui=Desktop(d,window(display,app)); time.sleep(2)
            ctx=context(shot(ui,"restart-unpinned")); assert "pinned" not in ctx and "beacon.md" in ctx,ctx
            close(ui)
        external=root/"outside.md"
        external.write_text("PRIVATE OUTSIDE CONTENT\n")
        old_atime=946684800_000_000_000
        os.utime(external, ns=(old_atime, external.stat().st_mtime_ns))
        files=list((home/"layouts"/"egui").glob("*.json")); assert len(files)==1
        invalid=layout(); invalid["document_pin"]="../outside.md"
        files[0].write_text(json.dumps(invalid))
        with child(args,env=env,cwd=project) as app:
            ui=Desktop(d,window(display,app)); time.sleep(2)
            path=shot(ui,"invalid-pin")
            ctx=context(path)
            assert "pinned" not in ctx and "outside" not in ctx,ctx
            assert external.stat().st_atime_ns == old_atime, "invalid pin read the outside file"
            close(ui)
        assert external.stat().st_atime_ns == old_atime, "outside file was read on shutdown"
        assert all(p.read_bytes()==data for p,data in originals.items())
    print(f"{fingerprint(binary)} document pin persistence verified")

if __name__=="__main__":
    parser=argparse.ArgumentParser(description=__doc__); parser.add_argument("binary",type=Path); parser.add_argument("output",type=Path)
    args=parser.parse_args(); check(args.binary.resolve(strict=True),args.output.resolve())
