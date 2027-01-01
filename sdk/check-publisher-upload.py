#!/usr/bin/env python3
"""Verify private Publisher upload in a disposable desktop with loopback only."""
import argparse
import csv
import hashlib
import io
import json
import mmap
import os
from pathlib import Path
import re
import shutil
import subprocess as sp
import tempfile
import time

from qt_xvfb import Desktop, X, XT, child, fingerprint, private_display, window


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for arg in ("binary", "output", "cli"):
        parser.add_argument(arg, type=Path)
    parser.add_argument("--cut-fixture", type=Path, default=Path("target/publisher-cut"))
    parser.add_argument("--assets", action="store_true", help="Verify thumbnail retry and ambiguous caption recovery")
    args = parser.parse_args()
    binary, output, cli = args.binary.resolve(strict=True), args.output.resolve(), args.cli.resolve(strict=True)
    # Refuse production builds before creating any process or entering Connect.
    with binary.open("rb") as f, mmap.mmap(f.fileno(), 0, access=mmap.ACCESS_READ) as data:
        if data.find(b"QT_PUBLISHER_LOOPBACK_ONLY") < 0:
            raise SystemExit("Refusing binary without the loopback-only test marker")
    output.mkdir(parents=True, exist_ok=True)
    fixture = args.cut_fixture.resolve(strict=True)
    with tempfile.TemporaryDirectory(prefix="qt-publisher-upload-", dir="/tmp") as tmp, private_display(60) as (display, d):
        root = Path(tmp)
        home, project = root / "agent", root / "project-first"
        home.mkdir()
        project.mkdir()
        shutil.copy2(fixture / "title-cards.mp4", project / "cut.mp4")
        shutil.copy2(fixture / "title-cards.srt", project / "cut.srt")
        if args.assets:
            shutil.copy2(fixture / "thumbnail.png", project / "thumbnail.png")
        (home / "projects.json").write_text(json.dumps({"projects": [{"path": str(project)}]}))
        env = dict(HOME=tmp, PATH=os.environ["PATH"], DISPLAY=display,
                   QT_CODING_AGENT_DIR=str(home), XDG_RUNTIME_DIR=tmp,
                   WGPU_BACKEND="vulkan", QT_PUBLISHER_LOOPBACK_ONLY="1", PI_OFFLINE="1")
        def workbench(*args):
            return sp.check_output([cli, "workbench", *map(str, args)], cwd=project, env=env, text=True).strip()
        package = root / "publisher.wspkg"
        pin = workbench("pack", Path("examples/workbenches/publisher").resolve(), package)
        workbench("install", package, pin)
        workbench("enable", pin)
        workbench("activate", pin, "publisher.ui")
        projects = list((home / "workbenches/projects").glob("project-*.json"))
        assert len(projects) == 1, projects
        book = home / "workbenches/publisher/example.youtube.publisher" / (projects[0].stem + ".json")
        book.parent.mkdir(parents=True, exist_ok=True)
        # Only an unreviewed metadata draft is seeded. The desktop must create
        # the evidence, local review, explicit approval and receipt itself.
        book.write_text(json.dumps({
            "version": 0, "evidence": None, "reviewed": None, "suggestion": None,
            "metadata": {
                "copy": {"title": "Field Notes Design", "description": "Original design study.", "chapters": []},
                "channel": "UCfixture81", "language": "en", "caption_language": "en" if args.assets else "",
                "captions": args.assets, "made_for_kids": False, "altered": False, "credits": ""
            }
        }))
        originals = {p: p.read_bytes() for p in project.iterdir()}
        def shot(ui, name):
            time.sleep(.8)
            path = output / (name + ".png")
            sp.run(["import", "-display", display, "-window", hex(ui.win), str(path)], check=True)
            return path
        def words(path):
            raw = sp.check_output(["tesseract", path, "stdout", "--psm", "11", "tsv"], stderr=sp.DEVNULL, text=True)
            return [r for r in csv.DictReader(io.StringIO(raw), delimiter="\t") if r["text"].strip()]
        def norm(s):
            return "".join(c for c in s.lower() if c.isalnum())
        def locate(path, label):
            rows = words(path)
            tokens = [norm(t) for t in label.split()]
            for i in range(len(rows) - len(tokens) + 1):
                part = rows[i:i + len(tokens)]
                if [norm(r["text"]) for r in part] != tokens:
                    continue
                if max(int(r["top"]) for r in part) - min(int(r["top"]) for r in part) > 22:
                    continue
                x = (min(int(r["left"]) for r in part) + max(int(r["left"])+int(r["width"]) for r in part)) // 2
                y = (min(int(r["top"]) for r in part) + max(int(r["top"])+int(r["height"]) for r in part)) // 2
                return x, y
            return None
        def click(ui, label, name, timeout=20, scroll=False):
            deadline = time.monotonic() + timeout
            while time.monotonic() < deadline:
                path = shot(ui, name)
                pos = locate(path, label)
                if pos:
                    if label == "Connect YouTube":
                        assert locate(path, "Local upload test"), "Loopback UI marker missing"
                    ui.click(*pos)
                    time.sleep(.7)
                    return
                if scroll:
                    XT.XTestFakeMotionEvent(d, -1, 1160, 750, 0)
                    for down in (1, 0):
                        XT.XTestFakeButtonEvent(d, 5, down, 0)
                    X.XFlush(d)
            raise AssertionError(f"Missing {label!r}: {path}")
        def type_text(ui, text):
            for c in text:
                ui.key({"." : "period", "_": "underscore", "-": "minus"}.get(c, c),
                       "Shift_L" if c.isupper() else None)
                time.sleep(.025)
        def enter(ui, x, y, text):
            ui.click(x, y)
            type_text(ui, text)
        def go_panel(ui):
            click(ui, "Develop", "layout")
            click(ui, "Show panel", "panels")
            click(ui, "YouTube Publisher", "publisher")
        def launch(log, callback):
            with log.open("wb") as stderr, child(
                [binary, "--cwd", project, "--no-extensions"], cwd=project, env=env, stderr=stderr
            ) as app:
                ui = Desktop(d, window(display, app))
                time.sleep(2)
                callback(ui)
        def wait_visible(ui, label, name):
            deadline = time.monotonic() + 40
            while time.monotonic() < deadline:
                path = shot(ui, name)
                if locate(path, label):
                    return path
            raise AssertionError(f"Missing {label!r}: {path}")
        def first(ui):
            go_panel(ui)
            click(ui, "Files", "files")
            enter(ui, 1030, 266, "cut.mp4")
            enter(ui, 1030, 314, "cut.srt")
            if args.assets:
                enter(ui, 1030, 362, "thumbnail.png")
            click(ui, "Prepare locally", "prepare")
            click(ui, "Review release", "review-tab")
            click(ui, "Save local review", "save-review", scroll=True)
            if args.assets:
                click(ui, "Request additional",
                      "caption-permission", scroll=True)
            click(ui, "Connect YouTube", "connect", scroll=True)
            click(ui, "Approve private upload", "approve", scroll=True)
            click(ui, "Start approved upload", "start", scroll=True)
            click(ui, "Resume or reconcile", "resume", scroll=True, timeout=40)
            if args.assets:
                # The first resumed asset attempt fails the thumbnail. A retry
                # uploads it and encounters an ambiguous caption response.
                wait_visible(ui, "Thumbnail pending", "thumbnail-failed")
                click(ui, "Resume or reconcile", "retry-assets", scroll=True, timeout=40)
                click(ui, "Check existing captions", "check-captions", scroll=True, timeout=40)
            deadline = time.monotonic() + 40
            while time.monotonic() < deadline:
                path = shot(ui, "verified")
                if locate(path, "Verified") and locate(path, "video81"):
                    break
            else:
                raise AssertionError(f"Verified video81 not visible: {path}")
        launch(output / "first.log", first)
        log = (output / "first.log").read_text(errors="replace")
        markers = re.findall(r"qt-publisher-fixture starts=(\d+) queries=(\d+) bytes=(\d+) sha256=([0-9a-f]{64}) private=true", log)
        assert markers, "Missing authenticated loopback verification marker"
        starts, queries, size, digest = markers[-1]
        assert int(starts) == 1 and int(queries) >= 1
        assert int(size) == (project / "cut.mp4").stat().st_size
        assert digest == hashlib.sha256(originals[project / "cut.mp4"]).hexdigest()
        if args.assets:
            asset_markers = re.findall(
                r"qt-publisher-assets thumbnails=(\d+) thumbnail_sha256=([0-9a-f]{64}) captions=(\d+) downloads=(\d+)",
                log,
            )
            assert asset_markers, "Missing authenticated asset verification marker"
            thumbnails, thumb_hash, captions, downloads = asset_markers[-1]
            assert int(thumbnails) == 1 and int(captions) == 1 and int(downloads) >= 1
            assert thumb_hash == hashlib.sha256(originals[project / "thumbnail.png"]).hexdigest()
        jobs = list((home / "workbenches/publisher").rglob("*.private-upload.json"))
        assert len(jobs) == 1, jobs
        saved = jobs[0].read_bytes()
        job = json.loads(saved)
        progress = job["progress"]
        assert progress["video_id"] == "video81"
        assert progress["channel"] == "UCfixture81"
        assert progress["phase"] == "Verified" and progress["privacy"] == "private"
        if args.assets:
            assert progress["caption_id"] == "caption81"
        assert b"fixture-token" not in saved and b"fixture-secret" not in saved
        def reopened(ui):
            go_panel(ui)
            current = shot(ui, "restart-panel")
            if not (locate(current, "Verified") and locate(current, "video81")):
                click(ui, "Review release", "restart-review")
            deadline = time.monotonic() + 20
            while time.monotonic() < deadline:
                path = shot(ui, "restarted")
                if locate(path, "Verified") and locate(path, "video81"):
                    break
            else:
                raise AssertionError(f"Saved video81 missing after restart: {path}")
        launch(output / "restart.log", reopened)
        assert jobs[0].read_bytes() == saved, "Restart changed saved receipt"
        assert all(p.read_bytes() == data for p, data in originals.items()), "Source changed"
        print("PASS: private loopback upload, interrupted/resumed, verified video81 and restart", fingerprint(binary))


if __name__ == "__main__":
    main()
