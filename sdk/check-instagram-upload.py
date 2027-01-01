#!/usr/bin/env python3
"""Exercise only the local Instagram publication fixture on a private Xvfb display."""
import argparse
import csv
from contextlib import contextmanager, ExitStack
import io
import json
import mmap
import os
from pathlib import Path
import runpy
import select
import shutil
import signal
import subprocess as sp
import tempfile
import time

from qt_xvfb import Desktop, X, XT, child, window

parser = argparse.ArgumentParser(description=__doc__)
for name in ("binary", "output", "cli", "images"):
    parser.add_argument(name, type=Path)
args = parser.parse_args()
binary = args.binary.resolve(strict=True)
# Require the debug-only fixture transport, not merely the shared environment flag.
with binary.open("rb") as executable, mmap.mmap(executable.fileno(), 0, access=mmap.ACCESS_READ) as image:
    if image.find(b"qt-carousel-fixture") < 0 or image.find(b"Local publication test") < 0:
        parser.error("binary does not contain the local carousel publication fixture")
out = args.output.resolve()
out.mkdir(parents=True, exist_ok=True)
editor = runpy.run_path(str(Path(__file__).with_name("measure-editor.py")))
scope = editor["desktop"].__wrapped__.__globals__
base = scope["fixture"]
alts = ["blue square on gold and rose", "navy on orange and teal", "red square in a gold frame"]
draft = {"brief": "contrast in three colours", "account": "studio",
         "caption": "colour in three frames", "disclosure": "none",
         "cards": [{"source": f, "alt": alt, "x": 500, "y": 500}
                   for f, alt in zip(("a.jpg", "b.jpg", "c.jpg"), alts)]}
original_child = scope["child"]


def fixture_child(*a, **kw):
    kw["env"]["QT_PUBLISHER_LOOPBACK_ONLY"] = "1"
    kw["env"]["QT_CAROUSEL_TEST_PORT"] = str(port)
    return original_child(*a, **kw)


scope["child"] = fixture_child


def fixture(root, port, source):
    home = base(root, port, source)
    project = root / "project-first"
    for name in ("a.jpg", "b.jpg", "c.jpg"):
        shutil.copy2(args.images / name, project / name)
    env = dict(HOME=str(root), QT_CODING_AGENT_DIR=str(home), PATH=os.environ["PATH"])

    def cli(*words):
        return sp.check_output([args.cli.resolve(), "workbench", *map(str, words)],
                               cwd=project, env=env, text=True).strip()

    package = root / "instagram.wspkg"
    pin = cli("pack", Path("examples/workbenches/instagram").resolve(), package)
    cli("install", package, pin)
    cli("enable", pin)
    cli("activate", pin, "instagram.ui")
    project_id, = (home / "workbenches/projects").glob("project-*.json")
    record = home / "workbenches/instagram/example.instagram.author" / (project_id.stem + ".json")
    record.parent.mkdir(parents=True, exist_ok=True)
    record.write_text(json.dumps({"draft": draft, "version": 1, "reviewed": None}))
    return home


def no_provider(handler):
    handler.send_error(403, "No provider calls are permitted")


@contextmanager
def fixture_server():
    with tempfile.TemporaryDirectory(prefix="qt-carousel-server-") as home, \
            (out / "fixture-server.log").open("wb") as stderr:
        env = dict(HOME=home, PATH=os.environ["PATH"], QT_CODING_AGENT_DIR=home,
                   QT_PUBLISHER_LOOPBACK_ONLY="1")
        proc = sp.Popen([binary, "--instagram-fixture"], stdin=sp.PIPE, stdout=sp.PIPE,
                        stderr=stderr, env=env)
        success = False
        try:
            if not select.select([proc.stdout], [], [], 15)[0]:
                raise RuntimeError("Carousel fixture did not announce its port")
            line = proc.stdout.readline().strip()
            if not line.isdigit() or not 0 < int(line) < 65536:
                raise RuntimeError("Invalid carousel fixture port")
            yield int(line)
            success = True
        finally:
            proc.stdin.close()
            try:
                proc.wait(timeout=10)
            except sp.TimeoutExpired:
                proc.kill()
                proc.wait()
            proc.stdout.close()
            if success and proc.returncode:
                raise RuntimeError(f"Carousel fixture exited with {proc.returncode}")
    if success:
        marker = "qt-carousel-fixture stages=3 retired=3 children=3 parents=1 posts=1"
        assert marker in (out / "fixture-server.log").read_text(errors="replace")


scope["fixture"] = fixture
editor["Stream"].do_POST = no_provider
with fixture_server() as port, editor["desktop"](binary, 60) as (ui, display, server, root), ExitStack() as processes:
    project = root / "project-first"
    record, = (root / "qt/workbenches/instagram/example.instagram.author").glob("project-*.json")
    originals = {p: p.read_bytes() for p in project.glob("*.jpg")}

    def shot(name):
        time.sleep(.65)
        path = out / (name + ".png")
        sp.run(["import", "-display", display, "-window", hex(ui.win), path], check=True)
        return path

    def locate(label, image, panel):
        raw = sp.check_output(["tesseract", image, "stdout", "--psm", "11", "tsv"],
                              stderr=sp.DEVNULL).decode()
        words = [r for r in csv.DictReader(io.StringIO(raw), delimiter="\t") if r["text"].strip()]
        norm = lambda s: "".join(c for c in s.lower() if c.isalnum())
        candidates = []
        for i in range(len(words)):
            for n in range(1, min(8, len(words)-i)+1):
                part = words[i:i+n]
                if panel and min(int(r["left"]) for r in part) < 930:
                    continue
                if max(int(r["top"]) for r in part)-min(int(r["top"]) for r in part) > 24:
                    continue
                if norm(" ".join(r["text"] for r in part)) == norm(label):
                    x = (min(int(r["left"]) for r in part) +
                         max(int(r["left"])+int(r["width"]) for r in part))//2
                    y = (min(int(r["top"]) for r in part) +
                         max(int(r["top"])+int(r["height"]) for r in part))//2
                    candidates.append((n, x, y))
        return min(candidates)[1:] if candidates else None

    def wheel(down):
        XT.XTestFakeMotionEvent(ui.d, -1, 1220, 720, 0)
        for _ in range(3):
            XT.XTestFakeButtonEvent(ui.d, 5 if down else 4, 1, 0)
            XT.XTestFakeButtonEvent(ui.d, 5 if down else 4, 0, 0)
            X.XFlush(ui.d)
            time.sleep(.04)

    def find(label, panel=True, scroll=True, click=True):
        deadline = time.monotonic()+25
        while time.monotonic() < deadline:
            image = shot(label.replace(" ", "-"))
            pos = locate(label, image, panel)
            if pos:
                if click:
                    ui.click(*pos)
                    time.sleep(.5)
                return image
            if scroll:
                wheel(True)
        raise AssertionError(f"Missing {label}: {image}")

    find("Develop", False, False)
    find("Show panel", False, False)
    find("Instagram Author", False, False)
    find("Preview all three")
    find("Review carousel")
    find("Publication details")
    find("Local publication test", click=False)
    find("Connect test account")
    find("Approve publication")
    find("Publish test carousel")
    find("Back to carousel")
    find("Publication details")
    job = record.with_suffix(".publication.json")
    interrupted = job.read_bytes()
    pending = json.loads(interrupted)
    assert pending["attempted"] and pending["receipt"] is None, pending
    (out / "first-process.log").write_text((root / "qt.log").read_text(errors="replace"))
    os.kill(server.app_pid, signal.SIGTERM)
    time.sleep(2)
    env = dict(HOME=str(root), PATH=os.environ["PATH"], DISPLAY=display,
               QT_CODING_AGENT_DIR=str(root / "qt"), XDG_RUNTIME_DIR=str(root),
               WGPU_BACKEND="vulkan", QT_PUBLISHER_LOOPBACK_ONLY="1",
               QT_CAROUSEL_TEST_PORT=str(port))

    def restart(log_name):
        stderr = processes.enter_context((out / log_name).open("wb"))
        app = processes.enter_context(child([binary, "--cwd", project, "--no-extensions"],
                                           env=env, cwd=root, stderr=stderr))
        return app, Desktop(ui.d, window(display, app))

    app, ui = restart("reconcile-process.log")
    time.sleep(2)
    image = shot("reconcile-restarted-view")
    if not locate("Publication details", image, True):
        assert locate("Preview all three", image, True), f"Instagram panel not restored: {image}"
        find("Preview all three")
    find("Publication details")
    find("Reconnect test account")
    find("Reconcile publication")
    find("Published", click=False)
    find("post88", click=False)
    deadline = time.monotonic()+20
    while time.monotonic() < deadline:
        saved = json.loads(job.read_text()) if job.exists() else {}
        if saved.get("receipt"):
            break
        time.sleep(.2)
    receipt = saved["receipt"]
    assert receipt["id"] == "post88" and receipt["caption"] == draft["caption"], receipt
    assert receipt["alt"] == alts and len(receipt["children"]) == 3, receipt
    assert receipt["children"] == saved["children"], receipt
    saved_bytes = job.read_bytes()
    for secret in (b"stage-only-fixture", b"access_token", b"bearer ", b"client_secret"):
        assert secret not in saved_bytes.lower()
    os.kill(app.pid, signal.SIGTERM)
    time.sleep(2)
    app, ui = restart("restarted-process.log")
    time.sleep(2)
    image = shot("restarted-view")
    if not locate("Publication details", image, True):
        assert locate("Preview all three", image, True), f"Instagram panel not restored: {image}"
        find("Preview all three")
    find("Publication details")
    find("Published", click=False)
    find("post88", click=False)
    assert job.read_bytes() == saved_bytes, "Restart altered saved job or receipt"
    assert all(p.read_bytes() == data for p, data in originals.items())
    assert json.loads(record.read_text())["draft"]["caption"] == draft["caption"]
    print("PASS: local publication reconciled once, persisted ordered receipt and reopened without mutation")
