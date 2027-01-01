#!/usr/bin/env python3
"""Verify local Instagram publication status on a private Xvfb display."""
import argparse
from contextlib import ExitStack
import csv
import hashlib
import io
import json
import os
from pathlib import Path
import signal
import subprocess as sp
import tempfile
import time

from qt_xvfb import Desktop, child, private_display, window


def main():
    p = argparse.ArgumentParser(description=__doc__)
    for name in ("binary", "output", "cli"):
        p.add_argument(name, type=Path)
    cleanup = p.add_mutually_exclusive_group()
    cleanup.add_argument("--retirement", action="store_true", help="Check interrupted retirement after three child IDs")
    cleanup.add_argument("--cleanup", action="store_true", help="Check pending staging cleanup activity")
    args = p.parse_args()
    out = args.output.resolve()
    out.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="qt-instagram-activity-") as tmp, \
            private_display(60) as (display, d), ExitStack() as processes:
        root = Path(tmp)
        home, project = root / "agent", root / "project-first"
        home.mkdir()
        project.mkdir()
        (home / "projects.json").write_text(json.dumps({"projects": [{"path": str(project)}]}))
        env = dict(HOME=tmp, PATH=os.environ["PATH"], DISPLAY=display,
                   QT_CODING_AGENT_DIR=str(home), XDG_RUNTIME_DIR=tmp,
                   WGPU_BACKEND="vulkan", PI_OFFLINE="1")

        def cli(*args):
            return sp.check_output([args_cli, "workbench", *map(str, args)], cwd=project,
                                   env=env, text=True).strip()

        args_cli = args.cli.resolve()
        package = root / "instagram.wspkg"
        pin = cli("pack", Path("examples/workbenches/instagram").resolve(), package)
        cli("install", package, pin)
        cli("enable", pin)
        cli("activate", pin, "instagram.ui")
        project_id, = (home / "workbenches/projects").glob("project-*.json")
        record = home / "workbenches/instagram/example.instagram.author" / (project_id.stem + ".json")
        record.parent.mkdir(parents=True, exist_ok=True)
        named_id = "a" * 32
        record.with_suffix(".campaigns.json").write_text(json.dumps([{"id": named_id, "name": "Type study"}]))
        named = record.with_suffix(".campaigns") / (named_id + ".json")
        named.parent.mkdir()
        project_hash = hashlib.sha256(json.dumps(str(project.resolve()), ensure_ascii=False,
                                                 separators=(",", ":")).encode()).hexdigest()
        alts = ["blue square", "gold circle", "red square"]
        draft = {"brief": "three shapes", "account": "studio", "caption": "Three shapes",
                 "disclosure": "none", "cards": [
                     {"source": f"{i}.jpg", "alt": alt, "x": 500, "y": 500}
                     for i, alt in enumerate(alts)]}

        def seed(path, campaign, published):
            revision = ("b" if published else "a") * 64
            path.write_text(json.dumps({"draft": draft, "version": 1,
                                       "reviewed": None if published else revision}))
            children = ["child1", "child2", "child3"] if published or args.retirement else []
            receipt = ({"id": "post81", "account": "account81", "permalink": "https://example.org/post81",
                        "children": children, "caption": draft["caption"], "alt": alts}
                       if published else None)
            job = {"campaign": campaign, "project": project_hash, "version": 1,
                   "revision": revision, "generation": 1, "digest": "c" * 64,
                   "account": {"id": "account81", "username": "studio",
                               "professional": True, "publish": True},
                   "staging": "https://example.org", "caption": draft["caption"], "alt": alts,
                   "hashes": ["d" * 64] * 3, "children": children,
                   "parent": "parent81" if published else None, "attempted": published,
                   "post": "post81" if published else None, "receipt": receipt}
            if args.retirement and not published:
                job["staged_until"] = [0, int(time.time()) + 900, 0]
                job["cleanup_pending"] = True
            if args.cleanup and not published:
                job["staged_until"] = [int(time.time()) + 900, 0, 0]
            path.with_suffix(".publication.json").write_text(json.dumps(job))

        seed(record, "main", False)
        seed(named, named_id, True)
        original = {p: p.read_bytes() for p in (record, named, record.with_suffix(".publication.json"),
                                                named.with_suffix(".publication.json"))}

        def start():
            app = processes.enter_context(child(
                [args.binary.resolve(), "--cwd", project, "--no-extensions"], cwd=project,
                env=env, stderr=sp.DEVNULL))
            ui = Desktop(d, window(display, app))
            time.sleep(2)
            return app, ui

        app, ui = start()

        def shot(name):
            time.sleep(1)
            path = out / (name + ".png")
            sp.run(["import", "-display", display, "-window", hex(ui.win), path], check=True)
            return path

        def words(path):
            data = sp.check_output(["tesseract", path, "stdout", "--psm", "11", "tsv"],
                                   stderr=sp.DEVNULL, text=True)
            return [r for r in csv.DictReader(io.StringIO(data), delimiter="\t") if r["text"].strip()]

        def click_label(label):
            image = shot("find-" + label.replace(" ", "-"))
            rows = words(image)
            norm = lambda s: "".join(c for c in s.lower() if c.isalnum())
            for row in rows:
                if norm(row["text"]) == norm(label):
                    ui.click(int(row["left"]) + int(row["width"]) // 2,
                             int(row["top"]) + int(row["height"]) // 2)
                    time.sleep(.6)
                    return
            raise AssertionError(f"Missing {label}: {image}")

        def text(path):
            return sp.check_output(["tesseract", path, "stdout", "--psm", "11"],
                                   stderr=sp.DEVNULL, text=True).lower()

        def activity(name, valid=True):
            # The Activity button stays in the status bar regardless of selected pane.
            ui.click(30, 866)
            image = shot(name)
            visible = text(image)
            assert "activity queue" in visible and "all projects" in visible, (image, visible)
            if valid:
                phase = "cleanup pending" if args.cleanup or args.retirement else "approved"
                assert all(s in visible for s in ("instagram", "studio", phase, "published", "post81")), visible
                assert "example.org" not in visible and "https://" not in visible, visible
            else:
                assert "publication record unavailable" in visible, visible
            ui.click(438, 33)  # Close the Activity queue window.
            time.sleep(.5)

        def reload_packages():
            ui.click(32, 24)
            time.sleep(.8)
            ui.click(90, 220)
            time.sleep(1)
            image = shot("workspace-packages")
            rows = words(image)
            reload = [r for r in rows if r["text"].lower() == "reload" and
                      300 < int(r["top"]) < 750]
            assert reload, f"Package reload missing: {image}"
            r = max(reload, key=lambda r: int(r["top"]))
            ui.click(int(r["left"]) + int(r["width"]) // 2,
                     int(r["top"]) + int(r["height"]) // 2)
            time.sleep(3)
            ui.click(921, 225)
            time.sleep(.5)

        activity("01-before-panel")
        assert all(p.read_bytes() == b for p, b in original.items())
        app.terminate()
        app.wait(timeout=5)
        app, ui = start()
        activity("02-restarted")
        click_label("Develop")
        click_label("Show")  # Replaced with the complete menu label below if needed.
        click_label("Instagram")
        click_label("Campaigns")
        picker = shot("03-campaign-picker")
        assert "type study" in text(picker) and "main carousel" in text(picker)
        click_label("Back")
        named.with_suffix(".publication.json").write_text("{broken")
        click_label("Reload")
        click_label("Discard")
        time.sleep(2)
        activity("04-invalid", valid=False)
        cli("disable", pin)
        reload_packages()
        ui.click(30, 866)
        disabled = shot("05-disabled")
        assert all(s not in text(disabled) for s in ("main carousel", "type study"))
        assert record.read_bytes() == original[record] and named.read_bytes() == original[named]
    print("PASS local Instagram activity, restart, campaigns, invalid and disabled records", "cleanup" if args.cleanup or args.retirement else "approved")


if __name__ == "__main__":
    main()
