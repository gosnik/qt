"""Verify both project groups' overflow and navigation on private Xvfb."""
import argparse
import json
import os
from pathlib import Path
import subprocess
import tempfile
import time

from qt_xvfb import Desktop, child, fingerprint, private_display, window


def check(binary, out):
    out.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory() as tmp, private_display(60) as (display, d):
        root = Path(tmp)
        home, first, second, sessions = (root / n for n in ("agent", "project-first", "project-second", "sessions"))
        for path in (home, first, second, sessions): path.mkdir()
        for prefix, project in (("Alpha", first), ("Bravo", second)):
            for n in range(11):
                id_ = f"{prefix.lower()}{n:02d}"
                rows = [{"type":"session", "version":3, "id":id_, "cwd":str(project), "timestamp":f"2026-01-{n+1:02d}T00:00:00Z"},
                        {"type":"session_info", "id":"name-"+id_, "parentId":None, "name":f"{prefix} {n:02d}", "timestamp":f"2026-01-{n+1:02d}T00:00:01Z"}]
                (sessions / f"{id_}.jsonl").write_text("".join(json.dumps(row)+"\n" for row in rows))
        before = {p.name:p.read_bytes() for p in sessions.glob("*.jsonl")}
        projects = home / "projects.json"
        projects.write_text(json.dumps({"projects":[{"path":str(first)}, {"path":str(second)}], "threads":{"alpha00":{"pinned":True}, "bravo00":{"pinned":True}}}))
        env = dict(HOME=tmp, PATH=os.environ["PATH"], DISPLAY=display, QT_CODING_AGENT_DIR=str(home), XDG_RUNTIME_DIR=tmp, WGPU_BACKEND="vulkan", PI_OFFLINE="1")
        def shot(ui, name):
            time.sleep(.9)
            path = out / f"{name}.png"
            subprocess.run(["import", "-display", display, "-window", hex(ui.win), str(path)], check=True)
            data = subprocess.check_output(["tesseract", path, "stdout"], stderr=subprocess.DEVNULL, text=True)
            (out / f"{name}.txt").write_text(data)
            return data
        with child([binary, "--cwd", first, "--session-dir", sessions, "--session", sessions / "alpha10.jsonl"], env=env, cwd=first) as app:
            ui = Desktop(d, window(display, app)); time.sleep(1)
            ui.click(170,66)
            text = shot(ui,"current-initial")
            assert "Alpha 00" in text and "Alpha 01" not in text, text
            ui.click(53,435)
            text = shot(ui,"current-all")
            assert "Alpha 01" in text and "Show less" in text, text
            ui.click(55, 498)
            text = shot(ui, "current-older-open")
            assert "Alpha 01" in text, text
            ui.click(55, 525)
            text = shot(ui,"current-less")
            assert "Alpha 01" in text and "Alpha 02" not in text and "Show all" in text, text
            ui.click(50, 170)
            text = shot(ui,"current-collapsed")
            crop = out / "collapsed-sidebar.png"
            subprocess.run(["convert", str(out / "current-collapsed.png"), "-crop", "260x700+0+80", str(crop)], check=True)
            sidebar = subprocess.check_output(["tesseract", crop, "stdout"], stderr=subprocess.DEVNULL, text=True)
            assert "Alpha 01" not in sidebar, sidebar
            ui.click(50, 170)
            text = shot(ui, "current-reexpanded")
            assert "Alpha 01" in text and "Show all" in text, text
            ui.click(50, 170)
            time.sleep(.4)
            ui.click(60, 200)
            text = shot(ui,"sibling-initial")
            assert "Bravo 00" in text and "Bravo 01" not in text, text
            ui.click(65, 516)
            text = shot(ui,"sibling-all")
            assert "Bravo 01" in text and "Show less" in text, text
            ui.click(65, 606)
            text = shot(ui,"sibling-less")
            assert "Bravo 01" not in text and "Show all" in text, text
            ui.click(65, 198)
            text = shot(ui,"sibling-collapsed")
            assert "Bravo 00" not in text, text
            ui.click(65, 198)
            time.sleep(.5)
            ui.click(65, 516)
            text = shot(ui,"sibling-expanded-again")
            assert "Bravo 01" in text, text
            ui.click(70, 578)
            for _ in range(100):
                info = subprocess.check_output(["xwininfo", "-display", display, "-id", hex(ui.win)], text=True)
                if "project-second" in info: break
                time.sleep(.1)
            else: raise AssertionError("Older sibling thread did not open")
            text = shot(ui,"sibling-older-open")
            assert "Bravo 01" in text, text
        assert {p.name:p.read_bytes() for p in sessions.glob("*.jsonl")} == before
    print(f"{fingerprint(binary)} thread overflow captured")

if __name__ == "__main__":
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument("binary",type=Path); p.add_argument("output",type=Path)
    a=p.parse_args(); check(a.binary.resolve(strict=True),a.output.resolve())
