#!/usr/bin/env python3
"""Check Instagram Author local transcript handoffs or a standalone portrait export."""
import argparse
import array
import shlex
import csv
from contextlib import ExitStack
import io
import json
import os
import re
from pathlib import Path
import shutil
import signal
import subprocess as sp
import sys
import time
import runpy

from qt_xvfb import Desktop, X, XT, child, window

p = argparse.ArgumentParser(description=__doc__)
p.add_argument("binary", type=Path)
p.add_argument("output", type=Path)
p.add_argument("cli", type=Path)
p.add_argument("cut_fixture", type=Path, nargs="?")
p.add_argument("images", type=Path)
mode = p.add_mutually_exclusive_group()
mode.add_argument("--story", action="store_true", help="Export a Story from the saved campaign without Publisher")
mode.add_argument("--reel", action="store_true", help="Exercise the local Reel shot-list flow")
mode.add_argument("--finished-reel", action="store_true", help="Review and export a finished Reel locally")
p.add_argument("--speech", action="store_true", help="Use the two-cue AAC fixture and capture FFplay output")
a = p.parse_args()
if a.speech and not a.finished_reel:
    p.error("--speech requires --finished-reel")
if not a.story and not a.cut_fixture:
    p.error("A Publisher cut fixture is required for transcript checks")
out = a.output.resolve()
out.mkdir(parents=True, exist_ok=True)
editor = runpy.run_path(str(Path(__file__).with_name("measure-editor.py")))
scope = editor["desktop"].__wrapped__.__globals__
base = scope["fixture"]


def fixture(root, port, source):
    home = base(root, port, source)
    if a.finished_reel:
        # This harness only. Never send audio to the user's desktop.
        player = shutil.which("ffplay")
        assert player
        wrapper = root / "bin/ffplay"
        wrapper.parent.mkdir()
        wrapper.write_text(
            "#!/bin/sh\nexport SDL_AUDIODRIVER=disk\n"
            f"export SDL_DISKAUDIOFILE={shlex.quote(str(root / 'sound.raw'))}\n"
            f'exec {shlex.quote(player)} "$@"\n')
        wrapper.chmod(0o700)
        os.environ["PATH"] = str(wrapper.parent) + os.pathsep + os.environ["PATH"]
    project = root / "project-first"
    if not a.story:
        for extension in ("mp4", "srt"):
            original = "reel" if a.finished_reel else "title-cards"
            if a.speech and extension == "mp4":
                original = "spoken"
            local = "reel" if a.finished_reel else "cut"
            shutil.copy2(a.cut_fixture / f"{original}.{extension}", project / f"{local}.{extension}")
    for name in ("a.jpg", "b.jpg", "c.jpg"):
        shutil.copy2(a.images / name, project / name)
    env = dict(HOME=str(root), QT_CODING_AGENT_DIR=str(home), PATH=os.environ["PATH"])

    def cli(*args):
        return sp.check_output([a.cli.resolve(), "workbench", *map(str, args)],
                               cwd=project, env=env, text=True).strip()

    for name, grant in (("publisher", "publisher.ui"), ("instagram", "instagram.ui")):
        if (a.story or a.finished_reel) and name == "publisher":
            continue
        pkg = root / (name + ".wspkg")
        pin = cli("pack", Path("examples/workbenches", name).resolve(), pkg)
        cli("install", pkg, pin)
        cli("enable", pin)
        cli("activate", pin, grant)
    project_id, = (home / "workbenches/projects").glob("project-*.json")
    record = home / "workbenches/instagram/example.instagram.author" / (project_id.stem + ".json")
    record.parent.mkdir(parents=True, exist_ok=True)
    record.write_text(json.dumps({
        "draft": {"brief": "Design notes", "account": "studio", "caption": "Colour studies",
                  "disclosure": "none", "cards": [
                      {"source": f, "alt": alt, "x": 500, "y": 500}
                      for f, alt in zip(("a.jpg", "b.jpg", "c.jpg"),
                                        ("Blue square", "Orange square", "Red square"))]},
        "version": 1, "reviewed": None,
    }))
    return home


scope["fixture"] = fixture
with editor["desktop"](a.binary.resolve(), 60) as (ui, display, server, root), ExitStack() as processes:
    project = root / "project-first"

    def shot(name):
        time.sleep(.65)
        path = out / (name + ".png")
        sp.run(["import", "-display", display, "-window", hex(ui.win), path], check=True)
        return path

    def locate(label, path, panel=True):
        raw = sp.check_output(["tesseract", path, "stdout", "--psm", "11", "tsv"],
                              stderr=sp.DEVNULL).decode()
        rows = [r for r in csv.DictReader(io.StringIO(raw), delimiter="\t") if r["text"].strip()]
        norm = lambda s: "".join(c for c in s.lower() if c.isalnum())
        found = []
        for i in range(len(rows)):
            for n in range(1, min(8, len(rows)-i)+1):
                part = rows[i:i+n]
                if panel and min(int(r["left"]) for r in part) < 930:
                    continue
                if max(int(r["top"]) for r in part)-min(int(r["top"]) for r in part) > 24:
                    continue
                if norm(" ".join(r["text"] for r in part)) == norm(label):
                    found.append((n, (min(int(r["left"]) for r in part)+max(int(r["left"])+int(r["width"]) for r in part))//2,
                                  (min(int(r["top"]) for r in part)+max(int(r["top"])+int(r["height"]) for r in part))//2))
        return min(found)[1:] if found else None

    def wheel(down=True):
        XT.XTestFakeMotionEvent(ui.d, -1, 1220, 720, 0)
        for _ in range(4):
            button = 5 if down else 4
            XT.XTestFakeButtonEvent(ui.d, button, 1, 0)
            XT.XTestFakeButtonEvent(ui.d, button, 0, 0)
            X.XFlush(ui.d)
            time.sleep(.04)

    def click(label, panel=True, scroll=False):
        deadline = time.monotonic()+25
        while time.monotonic() < deadline:
            image = shot(label.replace(" ", "-").replace("/", "-"))
            pos = locate(label, image, panel)
            if pos:
                ui.click(*pos)
                time.sleep(.6)
                return pos
            if scroll:
                wheel()
        raise AssertionError(f"Missing {label!r}: {image}")

    def type_text(text):
        for c in text:
            ui.key({".": "period", "-": "minus", " ": "space"}.get(c, c.lower()),
                   "Shift_L" if c.isupper() else None)
            time.sleep(.025)

    def field(label, value):
        pos = click(label)
        ui.click(pos[0], pos[1]+28)
        ui.key("a", "Control_L")
        type_text(value)

    def show_panel(name):
        click("Show panel", False)
        click(name, False)

    click("Develop", False)
    if a.finished_reel:
        record, = (root / "qt/workbenches/instagram/example.instagram.author").glob("project-*.json")
        baseline = record.read_bytes()
        show_panel("Instagram Author")
        click("Prepare Reel", scroll=True)
        field("Finished MP4", "reel.mp4")
        field("Subtitles", "reel.srt")
        field("Cover seconds", "2")
        field("Reel caption", "A finished field note from the harbour")
        field("Cover description", "Sunrise above the water")
        click("Review Reel", scroll=True)
        time.sleep(1)
        review = shot("finished-reel-review")
        assert locate("Export Reel", review) and locate("Sunrise above the water", review)
        click("Play Reel")
        deadline = time.monotonic() + 10
        while time.monotonic() < deadline:
            windows = sp.check_output(["xwininfo", "-display", display, "-root", "-tree"], text=True)
            player = re.search(r'(0x[0-9a-f]+) "QT Reel"', windows)
            if player:
                break
            time.sleep(.2)
        assert player, windows
        time.sleep(1)
        sp.run(["import", "-display", display, "-window", player[1], out / "playback.png"], check=True)
        assert "Dawn" in sp.check_output(["tesseract", out / "playback.png", "stdout", "--psm", "11"],
                                          stderr=sp.DEVNULL, text=True)
        XT.XTestFakeMotionEvent(ui.d, -1, 730, 460, 0)
        X.XFlush(ui.d)
        deadline = time.monotonic() + 15
        while not locate("Player closed", shot("play-complete")):
            assert time.monotonic() < deadline, "FFplay did not close successfully"
        if a.speech:
            # FFplay requests signed 16-bit native-endian samples. This fixture is mono 48 kHz.
            samples = array.array("h", (root / "sound.raw").read_bytes())
            peaks = [max(map(abs, samples[i:i+12000])) for i in range(0, len(samples), 12000)]
            (out / "audio-peaks.json").write_text(json.dumps(peaks))
            assert len(peaks) >= 22 and max(peaks[:9]) > 500 and max(peaks[12:21]) > 500, peaks
            assert max(peaks[9:12]) < 100 and max(peaks[21:]) < 100, peaks
        original = (project / "reel.mp4").read_bytes()
        (project / "reel.mp4").write_bytes(original + b"changed")
        click("Export Reel", scroll=True)
        refused = shot("finished-reel-refused")
        assert locate("Review again", refused) and not list(project.glob("reel-*/"))
        (project / "reel.mp4").write_bytes(original)
        click("Export Reel", scroll=True)
        shot("reel-complete")
        exported, = project.glob("reel-*/")
        assert sorted(f.name for f in exported.iterdir()) == [
            "caption.txt", "captions.srt", "cover.jpg", "description.txt", "reel.mp4"
        ]
        assert (exported / "reel.mp4").read_bytes() == original
        assert (exported / "captions.srt").read_bytes() == (a.cut_fixture / "reel.srt").read_bytes()
        assert record.read_bytes() == baseline
        assert not list((root / "qt/workbenches").rglob("*.publication.json"))
        shutil.copyfile(exported / "cover.jpg", out / "cover.jpg")
        assert (exported / "caption.txt").read_text() == "A finished field note from the harbour"
        assert (exported / "description.txt").read_text() == "Sunrise above the water"
        width, height = map(int, sp.check_output(
            ["identify", "-format", "%wx%h", exported / "cover.jpg"], text=True).split("x"))
        assert width * 16 == height * 9 and 0 < width <= 1080
        assert all((project / name).is_file() for name in ("a.jpg", "b.jpg", "c.jpg"))
        assert not server.streams and not list((root / "qt/workbenches").rglob("*.receipt.json"))
        print("PASS: finished Reel reviewed, drift-rechecked and exported privately")
        sys.exit(0)
    if a.story:
        record, = (root / "qt/workbenches/instagram/example.instagram.author").glob("project-*.json")
        original = record.read_bytes()
        show_panel("Instagram Author")
        click("Prepare Story", scroll=True)
        caption = "A day at the harbour"
        description = "Portrait of a blue square"
        field("Story caption", caption)
        field("Image description", description)
        click("Save Story draft")
        assert locate("Story draft saved", shot("story-saved"))
        private = record.with_suffix(".story-0.json")
        saved = json.loads(private.read_text())
        assert saved["revision"] == 1 and saved["draft"]["caption"] == caption
        assert saved["draft"]["description"] == description and record.read_bytes() == original
        assert not list(project.glob("story-*/"))

        # Restart the isolated desktop against the same project and grant.
        d = ui.d
        os.kill(server.app_pid, signal.SIGTERM)
        time.sleep(2)
        env = dict(HOME=str(root), PATH=os.environ["PATH"], DISPLAY=display,
                   QT_CODING_AGENT_DIR=str(root / "qt"), XDG_RUNTIME_DIR=str(root),
                   WGPU_BACKEND="vulkan")
        def reopen_author():
            app = processes.enter_context(child(
                [a.binary.resolve(), "--cwd", project, "--no-extensions"], env=env, cwd=root,
                stderr=sp.DEVNULL))
            view = Desktop(d, window(display, app))
            time.sleep(2)
            return app, view

        app, ui = reopen_author()
        if not locate("Guides", shot("restarted-carousel")):
            click("Develop", False)
            show_panel("Instagram Author")
        click("Prepare Story", scroll=True)
        restored = shot("story-restarted")
        assert locate("Saved draft", restored) and not locate("Export Story", restored)
        assert locate("Preview Story", shot("story-restarted-preview"))
        assert locate(caption, shot("story-restarted-caption"))
        assert locate(description, shot("story-restarted-description"))

        click("Preview Story")
        assert locate("Export Story", shot("story-review"))
        # Replace only the disposable project copy after the reviewed image is visible.
        original_photo = (project / "a.jpg").read_bytes()
        (project / "a.jpg").write_bytes(original_photo + b"changed")
        click("Export Story", scroll=True)
        refused = shot("story-refused")
        assert locate("Review again", refused) and not list(project.glob("story-*/"))
        (project / "a.jpg").write_bytes(original_photo)
        click("Edit Story")
        caption = "Blue square at the harbour"
        field("Story caption", caption)
        click("Preview Story")
        click("Export Story", scroll=True)
        shot("story-exported")
        story, = project.glob("story-*/")
        assert sorted(f.name for f in story.iterdir()) == ["caption.txt", "description.txt", "story.jpg"]
        assert (story / "caption.txt").read_text() == caption
        assert (story / "description.txt").read_text() == description
        dimensions = sp.check_output(["identify", "-format", "%wx%h", story / "story.jpg"], text=True)
        w, h = map(int, dimensions.split("x"))
        assert w * 16 == h * 9 and 0 < w <= 1080
        assert record.read_bytes() == original
        for name in ("a.jpg", "b.jpg", "c.jpg"):
            assert (a.images / name).read_bytes() == (project / name).read_bytes()
        assert not server.streams and not list((root / "qt/workbenches").rglob("*.publication.json"))
        assert saved == json.loads(private.read_text())
        app.terminate()
        app.wait(timeout=10)
        # A replacement at the same path must trigger a decision on reopening.
        shutil.copyfile(project / "b.jpg", project / "a.jpg")
        app, ui = reopen_author()
        if not locate("Guides", shot("changed-carousel")):
            click("Develop", False)
            show_panel("Instagram Author")
        click("Prepare Story", scroll=True)
        changed = shot("story-changed")
        assert locate("Photo changed", changed) and not locate("Preview Story", changed)
        assert not locate("Export Story", changed)
        click("Use saved text and crop")
        assert locate(description, shot("story-reused"))
        click("Preview Story")
        assert locate("Export Story", shot("story-new-review"))
        assert saved == json.loads(private.read_text()) and record.read_bytes() == original
        assert list(project.glob("story-*/")) == [story] and not server.streams
        print(f"PASS: Story {dimensions}, recovery, stale refusal, replacement decision and fresh preview")
        sys.exit(0)
    show_panel("YouTube Publisher")
    click("Files")
    ui.click(1030, 266); type_text("cut.mp4")
    ui.click(1030, 314); type_text("cut.srt")
    click("Prepare locally")
    click("Transcript")
    click("Use this transcript for suggestions")
    click("Draft suggestions")
    click("Use suggested title, description and chapters", scroll=True)
    # Set the remaining local review decisions.
    field("Target channel ID", "studio")
    field("Video language", "en")
    pos = click("Made for kids?", scroll=True)
    ui.click(pos[0]+55, pos[1])
    pos = click("Realistic altered content?", scroll=True)
    ui.click(pos[0]+90, pos[1])
    click("Review release", scroll=True)
    click("Save local review", scroll=True)
    time.sleep(2)
    releases = list((root / "qt/workbenches/publisher/example.youtube.publisher").glob("*.json"))
    assert len(releases) == 1, releases
    release = releases[0].read_bytes()
    assert json.loads(release)["reviewed"], release
    transcript = (project / "cut.srt").read_bytes()
    click("Develop", False)
    click("Show panel", False)
    click("Instagram Author", False)
    drafts = root / "qt/workbenches/instagram/example.instagram.author"
    record, = drafts.glob("project-*.json")
    original = record.read_bytes()
    click("From episode transcript", scroll=True)
    click("Main episode")
    preview = shot("outline-preview")
    crop = sp.check_output(["convert", preview, "-crop", "390x480+930+95",
                            "+repage", "-resize", "200%", "png:-"])
    visible = sp.check_output(["tesseract", "stdin", "stdout", "--psm", "6"],
                              input=crop, stderr=sp.DEVNULL).decode()
    for text in ("00:00.000", "00:12.000", "00:24.000", "shared left edge",
                 "title room to lead", "single accent"):
        assert text in visible, (text, visible, preview)
    cues = ["Grid Start with a shared left edge.", "Type Give the title room to lead.",
            "Colour Repeat a single accent."]
    if a.reel:
        click("Create Reel shot list", scroll=True)
        for shot_name, visual, access in (("Shot 1", "Wide harbour opening", "Describe harbour opening"),
                                          ("Shot 2", "Close lantern detail", "High contrast lantern detail"),
                                          ("Shot 3", "Return to pier", "Readable pier return")):
            click(shot_name, scroll=True)
            field("Visual direction", visual)
            field("Accessibility", access)
        field("Reel caption", "Field Notes at the harbour")
        click("Save shot list", scroll=True)
        click("Review shot list", scroll=True)
        click("Export shot list", scroll=True)
        shot("reel-exported")
        exports = list(project.glob("reel-shots-*.txt"))
        assert len(exports) == 1, exports
        exported = exports[0].read_text()
        for text in ("00:00.000", "00:12.000", "00:24.000", "00:36.000",
                     "Wide harbour opening", "Close lantern detail", "Return to pier",
                     "Describe harbour opening", "High contrast lantern detail",
                     "Readable pier return", "Field Notes at the harbour"):
            assert text in exported, text
        assert [exported.index(c) for c in cues] == sorted(exported.index(c) for c in cues)
        assert all(secret not in exported for secret in ("studio", "a.jpg", "b.jpg", "c.jpg", "cut.mp4"))
        persisted = list((root / "qt/workbenches/instagram/example.instagram.author").glob("*.reel.json"))
        assert len(persisted) == 1, persisted
        saved = json.loads(persisted[0].read_bytes())
        assert saved["version"] == 2 and record.read_bytes() == original
        assert [c["words"] for c in saved["source"]["cues"]] == cues
        assert [(c["start_ms"], c["end_ms"]) for c in saved["source"]["cues"]] == [
            (0, 12000), (12000, 24000), (24000, 36000)]
        assert releases[0].read_bytes() == release and (project / "cut.srt").read_bytes() == transcript
        assert not list((root / "qt/workbenches").rglob("*.publication.json"))
        click("Back to carousel", scroll=True)
        click("Reel shot list", scroll=True)
        click("Shot 2")
        reopened = shot("reel-reopened")
        assert locate("Close lantern detail", reopened) and locate("High contrast lantern detail", reopened)
        assert locate("Field Notes at the harbour", reopened)
        assert not server.streams and not list((root / "qt/workbenches").rglob("*.release.json"))
        assert record.read_bytes() == original and json.loads(persisted[0].read_bytes()) == saved
        (out / "shot-list.txt").write_text(exported)
        print("PASS: local Reel shot list saved, reviewed, exported and restored; Publisher unchanged")
        sys.exit(0)
    click("Fill blank purposes", scroll=True)
    click("Save draft", scroll=True)
    deadline = time.monotonic()+15
    while time.monotonic() < deadline:
        saved = json.loads(record.read_text())
        if saved["version"] == 2:
            break
        time.sleep(.2)
    assert saved["version"] == 2, saved
    assert [c["purpose"] for c in saved["draft"]["cards"]] == cues, saved
    assert releases[0].read_bytes() == release
    assert (project / "cut.srt").read_bytes() == transcript
    assert not list((root / "qt/workbenches").rglob("*.publication.json"))
    assert not list((root / "qt/workbenches").rglob("*.release.json"))
    assert not server.streams
    (out / "saved-draft.json").write_text(json.dumps(saved, indent=2))
    (out / "publisher-review.json").write_bytes(release)
    print("PASS: reviewed transcript copied to private purposes; Publisher unchanged; no publication job")
