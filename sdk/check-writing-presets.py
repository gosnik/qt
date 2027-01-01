"""Capture six writing presets on an isolated 1320px desktop."""
import argparse
import csv
import io
import json
import os
from pathlib import Path
from PIL import Image
import subprocess as sp
import tempfile
import time
from qt_xvfb import Desktop, X, XT, child, fingerprint, private_display, window


def check(binary, cli, out, scale):
    out.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="qt-presets-") as tmp, private_display(60, scale=scale) as (display,d):
        root=Path(tmp); home=root/"agent"; project=root/"project-first"; home.mkdir(); project.mkdir()
        prose=project/"Harbor.md"; prose.write_text("# Harbor\n\nA quiet crossing.\n")
        env=dict(HOME=tmp,PATH=os.environ["PATH"],DISPLAY=display,QT_CODING_AGENT_DIR=str(home),XDG_RUNTIME_DIR=tmp,WGPU_BACKEND="vulkan",PI_OFFLINE="1", WINIT_X11_SCALE_FACTOR=str(scale))
        def workbench(*args): return sp.check_output([cli,"workbench",*args],cwd=project,env=env,text=True).strip()
        pin=workbench("pack",Path("examples/workbenches/novelist").resolve(),root/"novelist.wspkg")
        workbench("install",root/"novelist.wspkg",pin); workbench("enable",pin)
        workbench("activate",pin,"graph.story.read","layout.compose","manuscript.ui")
        with child([binary,"--cwd",project,"--no-extensions"],cwd=project,env=env) as app:
            ui=Desktop(d,window(display,app,scale=scale)); time.sleep(2)
            def shot(name):
                time.sleep(.8); path=out/(name+".png")
                sp.run(["import","-display",display,"-window",hex(ui.win),str(path)],check=True)
                return path
            def words(path):
                text=sp.check_output(["tesseract",path,"stdout","--psm","11","tsv"],stderr=sp.DEVNULL,text=True)
                return [r for r in csv.DictReader(io.StringIO(text),delimiter="\t") if r["text"].strip()]
            def click_word(path,label,region=None):
                found=[r for r in words(path) if r["text"].lower().strip(".,…")==label.lower() and (region is None or region[0] <= int(r["left"]) <= region[1])]
                assert found,(label,path)
                r=found[0]; ui.click(int(r["left"])+int(r["width"])//2,int(r["top"])+int(r["height"])//2); time.sleep(.4)
            shot("initial"); ui.click(75*scale,270*scale); shot("harbor")
            def palette(name):
                ctrl=X.XKeysymToKeycode(d,X.XStringToKeysym(b"Control_L")); key=X.XKeysymToKeycode(d,X.XStringToKeysym(b"k"))
                XT.XTestFakeKeyEvent(d,ctrl,1,0); X.XFlush(d); time.sleep(.15)
                XT.XTestFakeKeyEvent(d,key,1,0); XT.XTestFakeKeyEvent(d,key,0,0); X.XFlush(d); time.sleep(.15)
                XT.XTestFakeKeyEvent(d,ctrl,0,0); X.XFlush(d); time.sleep(.4)
                for c in name.lower(): ui.key(c); time.sleep(.05)
                path=shot("palette-"+name.lower()); click_word(path,name,(300*scale,1000*scale))
            measured = {}
            expected = {"Compose": [254,1013], "Plan": [254,1039], "Explore": [280,1039], "Timeline": [280], "Review": [293,935], "Focus": []}
            panels = {"Compose": ["Navigator", "Manuscript", "Companion"], "Plan": ["Navigator", "Corkboard", "Companion"],
                      "Explore": ["Navigator", "Story relationships", "Companion"], "Timeline": ["Navigator", "Timeline", "Manuscript"],
                      "Review": ["Outline", "Manuscript", "Reference", "Companion"], "Focus": ["Manuscript"]}
            for name in ["Compose","Plan","Explore","Timeline","Review","Focus"]:
                palette(name)
                path=shot(name.lower())
                text=sp.check_output(["tesseract",path,"stdout","--psm","11"],stderr=sp.DEVNULL,text=True)
                (out/(name.lower()+".txt")).write_text(text)
                header=out/(name.lower()+"-header.png")
                sp.run(["convert",str(path),"-crop",f"{400*scale}x{45*scale}+{920*scale}+0","-resize",f"{300//scale}%",str(header)],check=True)
                header_text=sp.check_output(["tesseract",header,"stdout","--psm","6"],stderr=sp.DEVNULL,text=True)
                assert name.lower() in header_text.lower(), (name,header_text)
                assert "Harbor" in text, (name,text)
                for panel in panels[name]: assert panel.lower() in text.lower(), (name, panel, text)
                image = Image.open(path).convert("RGB")
                runs = []
                start = None
                for x in range(image.width):
                    divider = image.getpixel((x, 400 * scale)) == (28, 27, 26)
                    if divider and start is None: start = x
                    if not divider and start is not None:
                        if 3 * scale <= x - start <= 20 * scale and start > 10 * scale: runs.append((start + x - 1) // 2)
                        start = None
                measured[name] = runs
                assert len(runs) == len(expected[name]) and all(abs(a-b*scale) <= 8*scale for a,b in zip(runs, expected[name])), (name, runs)
            assert image.size == (1320*scale, 880*scale)
            observations={"binary":fingerprint(binary), "scale":scale, "viewport_px":list(image.size), "measured_split_x": measured,
                "notes":"Theme divider pixels at y=400. Plan, Explore and Timeline contributions are empty because the plain Markdown has no scenes or story links."}
            (out/"observations.json").write_text(json.dumps(observations,indent=2))
            assert prose.read_text()=="# Harbor\n\nA quiet crossing.\n"
    print(f"{fingerprint(binary)} six preset screenshots captured")

if __name__=="__main__":
    p=argparse.ArgumentParser(description=__doc__); p.add_argument("binary",type=Path); p.add_argument("cli",type=Path); p.add_argument("output",type=Path)
    p.add_argument("--scale", type=int, choices=(1,2), default=1)
    a=p.parse_args(); check(a.binary.resolve(strict=True),a.cli.resolve(strict=True),a.output.resolve(),a.scale)
