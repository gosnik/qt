"""Verify memory edit and supersession on a private Xvfb desktop."""
import argparse
import csv
import io
import json
import os
from pathlib import Path
import runpy
import sqlite3
import subprocess as sp
import tempfile
import time

from qt_xvfb import Desktop, X, XT, child, fingerprint, private_display, window

seed=runpy.run_path(str(Path(__file__).with_name("check-memory-desktop.py")))["seed"]


def check(binary,cli,out):
    out.mkdir(parents=True,exist_ok=True)
    with tempfile.TemporaryDirectory() as tmp, private_display(60) as (display,d):
        root=Path(tmp)
        home,project=root/"home",root/"project-first"
        home.mkdir()
        project.mkdir()
        (project/"evidence.md").write_text("Source evidence for candidate\n")
        (home/"settings.json").write_text(json.dumps({"memory":{"enabled":True}}))
        env=dict(HOME=tmp,PATH=os.environ["PATH"],DISPLAY=display,QT_CODING_AGENT_DIR=str(home),
                 XDG_RUNTIME_DIR=tmp,WGPU_BACKEND="vulkan")
        db=seed(cli,env,project,home)
        with sqlite3.connect(db) as conn:
            conn.execute("UPDATE memories SET scope_key=replace(scope_key,'repository|','exact|'), scope_kind='exact' WHERE content IN ('First candidate evidence','Second candidate evidence')")
            conn.execute("UPDATE memories SET status='candidate' WHERE content='First candidate evidence'")
        def rows():
            with sqlite3.connect(db) as conn:
                conn.row_factory=sqlite3.Row
                result=[dict(r) for r in conn.execute("SELECT * FROM memories ORDER BY content")]
                for r in result:
                    r["tags"]=[t[0] for t in conn.execute("SELECT tag FROM memory_tags WHERE memory_id=?",(r["id"],))]
                return result
        ui=None
        def shot(name):
            time.sleep(.6)
            path=out/(name+".png")
            sp.run(["import","-display",display,"-window",hex(ui.win),path],check=True)
            return path
        def click(label,dy=0):
            for _ in range(18):
                path=shot("_locate")
                rows=list(csv.DictReader(io.StringIO(sp.check_output(
                    ["tesseract",path,"stdout","tsv"],text=True,stderr=sp.DEVNULL)),delimiter="\t"))
                words=[w.strip(",.:") for w in label.lower().split()]
                for i in range(len(rows)-len(words)+1):
                    group=rows[i:i+len(words)]
                    if [r["text"].lower().strip(",.:") for r in group]==words:
                        r=group[0]
                        ui.click(int(r["left"])+int(r["width"])//2,int(r["top"])+int(r["height"])//2+dy)
                        time.sleep(.7)
                        return
                for _ in range(5):
                    XT.XTestFakeButtonEvent(d,5,1,0)
                    XT.XTestFakeButtonEvent(d,5,0,0)
                X.XFlush(d)
            raise AssertionError("Missing "+label)
        def type_text(s):
            for ch in s:
                ui.key("space" if ch==" " else ch.lower(),"Shift_L" if ch.isupper() else None)
                time.sleep(.035)
        with child([binary,"--cwd",project,"--no-extensions"],env=env,cwd=project) as app:
            ui=Desktop(d,window(display,app))
            X.XResizeWindow(d,ui.win,1320,990)
            X.XFlush(d)
            time.sleep(2)
            ui.key("k","Control_L")
            time.sleep(.6)
            type_text("memory")
            ui.key("Return")
            time.sleep(.6)
            ui.click(966,925)
            time.sleep(1)
            ui.click(1100,66)
            click("Memories")
            click("First candidate evidence")
            click("Edit or supersede")
            # Label click does not focus the field. Locate and click just below.
            ui.click(1060,525)
            type_text("verified")
            click("Reason for the record",dy=23)
            type_text("confirmed evidence")
            click("Review change")
            shot("review-edit")
            click("Confirm change")
            time.sleep(1)
            first=next(r for r in rows() if r["content"]=="First candidate evidence")
            assert "verified" in first["tags"],first
            click("First candidate evidence")
            click("Edit or supersede")
            click("Supersede")
            click("Second candidate evidence")
            click("Reason for the record",dy=23)
            type_text("replacement evidence")
            click("Review change")
            shot("review-supersede")
            click("Confirm change")
            time.sleep(1)
            result=rows()
            first=next(r for r in result if r["content"]=="First candidate evidence")
            second=next(r for r in result if r["content"]=="Second candidate evidence")
            assert first["status"]=="superseded",first
            assert first["superseded_by"]==second["id"],first
            assert "verified" in first["tags"],first
            with sqlite3.connect(db) as conn:
                audit=list(conn.execute("SELECT * FROM audit_events"))
            assert "confirmed evidence" in str(audit) and "replacement evidence" in str(audit),audit
            shot("confirmed")
            (out/"results.json").write_text(json.dumps({"memories":result,"audit":audit,
                "binary_sha256":fingerprint(binary)},indent=2,default=str))
    print("Memory management passed")


if __name__=="__main__":
    p=argparse.ArgumentParser()
    p.add_argument("binary",type=Path)
    p.add_argument("cli",type=Path)
    p.add_argument("output",type=Path)
    a=p.parse_args()
    check(a.binary.resolve(strict=True),a.cli.resolve(strict=True),a.output.resolve())
