"""Inspect thread organization on a private Xvfb display with disposable projects."""
import argparse
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import time
from qt_xvfb import Desktop, X, XT, child, fingerprint, private_display, window


def check(binary, out, steps, failure=None):
    out.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory() as tmp, private_display(60) as (display, d):
        root = Path(tmp)
        home, source, dest, sessions = (root / n for n in ("agent", "project-first", "project-second", "sessions"))
        for p in (home, source, dest, sessions):
            p.mkdir()
        for id_, title in (("first", "Moving thread"), ("second", "Other thread")):
            rows = [{"type": "session", "version": 3, "id": id_, "timestamp": "2026-01-01T00:00:00Z", "cwd": str(source)},
                    {"type": "message", "id": "user-" + id_, "parentId": None,
                     "timestamp": "2026-01-01T00:00:01Z", "message": {"role": "user", "content": title}},
                    {"type": "message", "id": "assistant-" + id_, "parentId": "user-" + id_,
                     "timestamp": "2026-01-01T00:00:02Z", "message": {"role": "assistant",
                     "content": [{"type": "text", "text": "Saved reply"}], "provider": "fixture",
                     "model": "test", "usage": {}, "stopReason": "stop"}},
                    {"type": "session_info", "id": "name-" + id_, "parentId": None, "timestamp": "2026-01-01T00:00:01Z", "name": title}]
            (sessions / (id_ + ".jsonl")).write_text("".join(json.dumps(r) + "\n" for r in rows))
        (home / "projects.json").write_text(json.dumps({"projects": [{"path": str(source)}, {"path": str(dest)}],
            "threads": {"first": {"pinned": True}}}))
        env = dict(HOME=tmp, PATH=os.environ["PATH"], DISPLAY=display, QT_CODING_AGENT_DIR=str(home),
                   XDG_RUNTIME_DIR=tmp, WGPU_BACKEND="vulkan", PI_OFFLINE="1")
        with child([binary, "--cwd", source, "--session-dir", sessions], env=env, cwd=source) as app:
            ui = Desktop(d, window(display, app))
            def shot(name):
                time.sleep(.8)
                subprocess.run(["import", "-display", display, "-window", hex(ui.win), str(out / (name + ".png"))], check=True)
            shot("initial")
            if failure:
                def text(name):
                    shot(name)
                    return subprocess.check_output(
                        ["tesseract", str(out / (name + ".png")), "stdout", "--psm", "11"],
                        stderr=subprocess.DEVNULL, text=True).lower()

                def click(x, y):
                    ui.click(x, y)
                    time.sleep(0.5)

                def control(key):
                    code = X.XKeysymToKeycode(d, X.XStringToKeysym(b"Control_L"))
                    XT.XTestFakeKeyEvent(d, code, 1, 0)
                    X.XFlush(d)
                    time.sleep(0.12)
                    ui.key(key)
                    time.sleep(0.23)
                    XT.XTestFakeKeyEvent(d, code, 0, 0)
                    X.XFlush(d)

                def draft_copy():
                    with child([sys.executable, "-c",
                        "import tkinter as t; r=t.Tk(); r.withdraw(); r.clipboard_clear(); r.clipboard_append('sentinel'); r.update(); r.mainloop()"],
                        env=env):
                        time.sleep(0.4)
                        click(1100, 750)
                        control("a")
                        control("c")
                        time.sleep(0.3)
                        return subprocess.check_output([sys.executable, "-c",
                            "import tkinter as t,sys; r=t.Tk(); r.withdraw(); sys.stdout.write(r.clipboard_get())"],
                            env=env, timeout=3).decode()

                def label(word):
                    import csv
                    import io
                    shot("_menu")
                    tsv = subprocess.check_output(
                        ["tesseract", str(out / "_menu.png"), "stdout", "--psm", "11", "tsv"],
                        stderr=subprocess.DEVNULL, text=True)
                    for row in csv.DictReader(io.StringIO(tsv), delimiter="\t"):
                        if row["text"].lower().strip("….,") == word:
                            click(int(row["left"]) + int(row["width"]) // 2,
                                  int(row["top"]) + int(row["height"]) // 2)
                            return
                    raise AssertionError(f"Missing menu label {word}")

                click(170, 65)  # Threads
                click(90, 198)  # pinned Moving thread in expanded project-first
                click(1035, 106)  # Chat
                click(1100, 750)
                for key in "draftsentinel":
                    ui.key(key)
                    time.sleep(0.08)
                before = text("before-failure")
                assert draft_copy() == "draftsentinel", before
                state = (home / "projects.json").read_bytes()
                contents = {p.name: p.read_bytes() for p in sessions.glob("*.jsonl")}
                # The real project-store lock cannot be opened as a file.
                lock = home / "projects.json.lock"
                lock.unlink(missing_ok=True)
                lock.mkdir()
                try:
                    if failure == "archive":
                        click(162, 200)
                        label("archive")
                    else:
                        click(137, 260)  # Other thread, which is not selected
                        label("move")
                        dialog = text("move-dialog")
                        assert "move thread to project" in dialog, dialog
                        click(445, 457)  # destination in the project chooser
                    after = text("after-failure")
                    expected = "thread settings" if failure == "archive" else "thread change failed"
                    assert expected in after, after
                    assert draft_copy() == "draftsentinel", after
                    assert "moving thread" in after and "projectfirst" in after.replace(" ", "").replace("-", ""), after
                    assert (home / "projects.json").read_bytes() == state
                    assert {p.name: p.read_bytes() for p in sessions.glob("*.jsonl")} == contents
                finally:
                    lock.rmdir()
                (out / "observations.json").write_text(json.dumps({
                    "binary": fingerprint(binary), "failure": failure,
                    "store_failure": "projects.json.lock replaced with directory",
                    "draft": "draftsentinel retained", "sessions_unchanged": True,
                    "project_store_unchanged": True}, indent=2) + "\n")
                print(f"{failure} failure gate passed; evidence in {out}")
                return
            for step in steps:
                name, value = step.split(":", 1)
                if name in ("type", "replace"):
                    if name == "replace":
                        ui.key("a", "Control_L")
                    for c in value:
                        ui.key({" ": "space", "-": "minus"}.get(c, c.lower()), "Shift_L" if c.isupper() else None)
                        time.sleep(.18)
                else:
                    ui.click(*map(int, value.split(",")))
                shot(name if name != "type" else "typed")
            (out / "sessions.json").write_text(json.dumps({p.name: p.read_text() for p in sessions.glob("*.jsonl")}, indent=2))
            (out / "flags.json").write_text((home / "projects.json").read_text())
            if any(step.startswith("moved:") for step in steps):
                moved = json.loads((sessions / "first.jsonl").read_text().splitlines()[0])
                other = json.loads((sessions / "second.jsonl").read_text().splitlines()[0])
                assert moved["cwd"] == str(dest), moved
                assert other["cwd"] == str(source), other
                state = json.loads((home / "projects.json").read_text())
                dest_id = next(p["id"] for p in state["identities"] if p["path"] == str(dest))
                assert state["project_threads"][dest_id]["first"]["pinned"]
    print(f"{fingerprint(binary)} captured thread move evidence")


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("binary", type=Path)
    p.add_argument("output", type=Path)
    p.add_argument("--step", action="append", default=[])
    p.add_argument("--failure", choices=("archive", "move"))
    a = p.parse_args()
    check(a.binary.resolve(strict=True), a.output.resolve(), a.step, a.failure)
