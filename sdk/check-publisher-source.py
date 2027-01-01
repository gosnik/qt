#!/usr/bin/env python3
"""Exercise Publisher's saved source link in a disposable desktop project."""
import argparse
import csv
import hashlib
import io
import json
import os
from pathlib import Path
import runpy
import shutil
import signal
import subprocess as sp
import time
from qt_xvfb import Desktop, child, window

p = argparse.ArgumentParser(description=__doc__)
p.add_argument("binary", type=Path)
p.add_argument("output", type=Path)
p.add_argument("cli", type=Path)
p.add_argument("--cut-fixture", type=Path, metavar="DIR", help="Run the final-cut source flow with title-cards.mp4 from DIR")
p.add_argument("--import-script", action="store_true", help="Review and reimport a source-linked Markdown script")
p.add_argument("--footage", action="store_true", help="Review and link a shot range from the local cut")
p.add_argument("--thumbnails", action="store_true", help="Compare cut frames and reopen the local selection")
a = p.parse_args()
if (a.import_script or a.footage or a.thumbnails) and not a.cut_fixture:
    p.error("--import-script, --thumbnails and --footage require --cut-fixture DIR")
if sum((a.import_script, a.footage, a.thumbnails)) > 1:
    p.error("Choose one desktop gate")
out = a.output.resolve()
out.mkdir(parents=True, exist_ok=True)
editor = runpy.run_path(str(Path(__file__).with_name("measure-editor.py")))
scope = editor["desktop"].__wrapped__.__globals__
base = scope["fixture"]
fixtures = Path("sdk/fixtures/publisher").resolve()
SCRIPT = ("# Three design tips\n\n"
          "## Grid\n\nStart with a shared left edge.\n\n"
          "## Type\n\nGive the title room to lead.\n\n"
          "## Colour\n\nRepeat a single accent.\n")


def fixture(root, port, source):
    home = base(root, port, source)
    project = root / "project-first"
    shutil.copy2(fixtures / "title-cards.srt", project / "cut.srt")
    if a.cut_fixture:
        shutil.copy2(a.cut_fixture / "title-cards.mp4", project / "cut.mp4")
    if a.import_script:
        (project / "script.md").write_text(SCRIPT)
    env = dict(HOME=str(root), QT_CODING_AGENT_DIR=str(home), PATH=os.environ["PATH"])

    def cli(*args):
        return sp.check_output([a.cli.resolve(), "workbench", *map(str, args)],
                               cwd=project, env=env, text=True).strip()

    pkg = root / "publisher.wspkg"
    pin = cli("pack", Path("examples/workbenches/publisher").resolve(), pkg)
    cli("install", pkg, pin)
    cli("enable", pin)
    cli("activate", pin, "publisher.ui")
    projects = list((home / "workbenches/projects").glob("project-*.json"))
    assert len(projects) == 1, projects
    book = home / "workbenches/publisher/example.youtube.publisher" / (projects[0].stem + ".authoring.json")
    if a.import_script:
        assert not book.exists()
        return home
    book.parent.mkdir(parents=True, exist_ok=True)
    beats = []
    for i, (title, line) in enumerate((
        ("Grid", "Start with a shared left edge."),
        ("Type", "Give the title room to lead."),
        ("Colour", "repeat two accents."),
    )):
        beats.append({
            "id": f"beat-{i}", "title": title, "line": line, "source": "cut.srt",
            "seconds": 12, "cue": i, "shots": [
                {"id": f"shot-{i}", "role": "Title card", "status": "Planned", "required": bool(a.cut_fixture and i == 1)}
            ],
        })
    data = {"version": 1, "script": {"brief": "three design tips", "beats": beats},
            "history": [], "sources": {
                "cut.srt": hashlib.sha256((project / "cut.srt").read_bytes()).hexdigest()
            }}
    book.write_text(json.dumps(data))
    return home


scope["fixture"] = fixture
with editor["desktop"](a.binary.resolve(), 60) as (ui, display, server, root):
    def shot(name):
        time.sleep(.7)
        path = out / (name + ".png")
        sp.run(["import", "-display", display, "-window", hex(ui.win), path], check=True)
        return path

    def words(path):
        raw = sp.check_output(["tesseract", path, "stdout", "--psm", "11", "tsv"], stderr=sp.DEVNULL).decode()
        return [r for r in csv.DictReader(io.StringIO(raw), delimiter="\t") if r["text"].strip()]

    def locate(label, path):
        rows = words(path)
        norm = lambda s: "".join(c for c in s.lower() if c.isalnum())
        for i in range(len(rows)):
            for n in range(1, min(7, len(rows)-i)+1):
                part = rows[i:i+n]
                if max(int(r["top"]) for r in part)-min(int(r["top"]) for r in part)>25:
                    continue
                found = norm(" ".join(r["text"] for r in part))
                if found == norm(label) or (label == "To check" and found.startswith(norm(label))) or (label == "Missing shot" and norm(label) in found):
                    return ((min(int(r["left"]) for r in part)+max(int(r["left"])+int(r["width"]) for r in part))//2,
                            (min(int(r["top"]) for r in part)+max(int(r["top"])+int(r["height"]) for r in part))//2)
        return None

    def click(label, name):
        path = shot(name)
        pos = locate(label, path)
        if not pos:
            raise AssertionError(f"Missing {label!r} in {path}")
        ui.click(*pos)
        time.sleep(.6)

    def crop_text(path, region):
        crop = sp.check_output(["convert", path, "-crop", region, "-resize", "200%", "png:-"])
        return sp.check_output(["tesseract", "stdin", "stdout", "--psm", "6"],
                               input=crop, stderr=sp.DEVNULL).decode().lower()

    def require(path, region, *labels):
        text = crop_text(path, region)
        for label in labels:
            assert label.lower() in text, (label, text, path)

    source = root / "project-first/cut.srt"
    original = source.read_bytes()
    shot("initial")
    click("Develop", "layout-menu")
    click("Show panel", "show-panel")
    click("YouTube Publisher", "publisher-tab")
    if a.thumbnails:
        project = source.parent
        video = project / "cut.mp4"
        before = video.read_bytes()

        def compare(prefix):
            click("Files", prefix+"files")
            for y, text in ((266,"cut.mp4"), (314,"cut.srt")):
                ui.click(1030,y)
                for char in text:
                    ui.key("period" if char == "." else char)
                    time.sleep(.02)
            click("Prepare locally", prefix+"prepare")
            time.sleep(3)
            click("Choose a thumbnail", prefix+"transcript")
            time.sleep(4)
            return shot(prefix+"candidates")

        choices = compare("initial-")
        click("00:12.000", "type")
        selected = shot("selected")
        click("Save and use frame", "save")
        time.sleep(2)
        image = project / "thumbnail-12000-1.png"
        shot("chosen")
        assert image.read_bytes().startswith(b"\x89PNG")
        record, = (root / "qt/workbenches").rglob("*.thumbnail.json")
        data = json.loads(record.read_bytes())
        assert data["time_ms"] == 12000 and data["cue"] == 1
        assert data["video_hash"] == hashlib.sha256(before).hexdigest()
        assert data["output_hash"] == hashlib.sha256(image.read_bytes()).hexdigest()
        assert data["path"] == image.name and data["version"] == 1
        assert video.read_bytes() == before and source.read_bytes() == original
        assert not list((root / "qt/workbenches").rglob("*.release.json"))
        assert not server.streams
        # Reopen the same disposable desktop profile from its saved state.
        env = dict(HOME=str(root), PATH=os.environ["PATH"], DISPLAY=display,
                   QT_CODING_AGENT_DIR=str(root / "qt"), XDG_RUNTIME_DIR=str(root),
                   WGPU_BACKEND="vulkan")
        os.kill(server.app_pid, signal.SIGTERM)
        time.sleep(1)
        with child([a.binary.resolve(), "--cwd", project, "--no-extensions"],
                   cwd=root, env=env) as reopened:
            ui = Desktop(ui.d, window(display, reopened))
            time.sleep(2)
            restarted = shot("thumbnail-restarted")
            if not locate("Prepare locally", restarted):
                click("Develop", "restart-layout-menu")
                click("Show panel", "restart-show-panel")
                click("YouTube Publisher", "restart-publisher-tab")
            current = compare("reopened-")
            require(current, "375x390+930+205", "Last choice", "thumbnail-12000-1.png")
            click("Use saved choice", "restore")
            time.sleep(1)
            require(shot("restored"), "375x420+930+105", "thumbnail-12000-1.png", "Prepare locally")
            assert json.loads(record.read_bytes()) == data
            assert hashlib.sha256(image.read_bytes()).hexdigest() == data["output_hash"]
            assert not list((root / "qt/workbenches").rglob("*.release.json"))
            assert video.read_bytes() == before and source.read_bytes() == original
            assert not server.streams
        print("PASS: thumbnail comparison, Type frame, restart, explicit reuse and unchanged release")
    elif a.import_script:
        project = root / "project-first"
        script = project / "script.md"
        video = project / "cut.mp4"
        original_video = video.read_bytes()
        original_transcript = source.read_bytes()
        books = home_books = root / "qt/workbenches/publisher/example.youtube.publisher"

        def type_text(text):
            for c in text:
                ui.key({".": "period", "-": "minus", " ": "space"}.get(c, c))
                time.sleep(.02)

        def book_files():
            return list(books.glob("*.authoring.json"))

        def book_at_version(version):
            deadline = time.monotonic() + 15
            while time.monotonic() < deadline:
                files = book_files()
                if len(files) == 1:
                    data = json.loads(files[0].read_text())
                    if data["version"] == version:
                        return files[0], data
                time.sleep(.2)
            raise AssertionError(f"Missing saved book revision {version}: {book_files()}")

        def check_private():
            assert video.read_bytes() == original_video
            assert source.read_bytes() == original_transcript
            assert not list((root / "qt/workbenches").rglob("*.release.json"))
            assert not server.streams, "Unexpected provider request"

        click("Files", "files-tab")
        ui.click(1030, 266); type_text("cut.mp4")
        ui.click(1030, 314); type_text("cut.srt")
        click("Prepare locally", "before-prepare")
        time.sleep(4)
        click("Script & shots", "script-tab")
        click("Import Markdown script", "import-open")
        click("Preview script", "import-before-preview")
        preview = shot("import-preview")
        require(preview, "370x600+935+200", "Grid", "Type", "Colour")
        assert not book_files(), "Preview wrote the book"
        click("Cancel import", "import-before-cancel")
        assert not book_files(), "Cancel wrote the book"
        click("Import Markdown script", "import-reopen")
        click("Preview script", "import-before-stale")
        script.write_text(SCRIPT + "\n")
        click("Save imported script", "import-stale-save")
        stale = shot("import-stale-refusal")
        assert "script source changed" in crop_text(stale, "380x700+925+120"), stale
        assert not book_files(), "Stale preview wrote the book"
        # The current source must be explicitly previewed again.
        if locate("Cancel import", stale):
            click("Cancel import", "import-stale-cancel")
            click("Import Markdown script", "import-fresh-open")
        click("Preview script", "import-fresh-preview")
        click("Save imported script", "import-fresh-save")
        book, saved = book_at_version(1)
        beats = saved["script"]["beats"]
        assert [b["title"] for b in beats] == ["Grid", "Type", "Colour"], beats
        ids = {b["title"]: b["id"] for b in beats}
        shots = {b["title"]: b["shots"] for b in beats}
        assert len(set(ids.values())) == 3
        assert len({s["id"] for b in beats for s in b["shots"]}) == 3
        assert all(b["source"] == "script.md" for b in beats)
        assert saved["sources"]["script.md"] == hashlib.sha256(script.read_bytes()).hexdigest()
        assert not saved["history"]
        check_private()
        # Reopen the same disposable desktop profile from its saved state.
        env = dict(HOME=str(root), PATH=os.environ["PATH"], DISPLAY=display,
                   QT_CODING_AGENT_DIR=str(root / "qt"), XDG_RUNTIME_DIR=str(root),
                   WGPU_BACKEND="vulkan")
        os.kill(server.app_pid, signal.SIGTERM)
        time.sleep(1)
        with child([a.binary.resolve(), "--cwd", project, "--no-extensions"],
                   cwd=root, env=env) as reopened:
            ui = Desktop(ui.d, window(display, reopened))
            time.sleep(2)
            restarted = shot("import-restarted")
            if not locate("Script & shots", restarted):
                click("Develop", "restart-layout-menu")
                click("Show panel", "restart-show-panel")
                click("YouTube Publisher", "restart-publisher-tab")
            click("Script & shots", "restart-script-tab")
            reopened_view = shot("import-reopened-script")
            require(reopened_view, "370x600+935+200", "Grid", "Type", "Colour")
            reordered = ("# Revised design promise\n\n"
                         "## Type\n\nIncoming type wording.\n\n"
                         "## Grid\n\nIncoming grid wording.\n\n"
                         "## Colour\n\nRepeat a single accent.\n")
            script.write_text(reordered)
            click("Import Markdown script", "reimport-open")
            click("Preview script", "reimport-preview")
            choices = shot("reimport-choices")
            require(choices, "380x650+930+190", "Use incoming promise", "Use incoming line", "Incoming type wording", "Incoming grid wording")
            ui.click(949, 465)  # Type's first incoming-line checkbox; promise and Grid remain unchecked.
            shot("reimport-type-selected")
            click("Save imported script", "reimport-save")
            _, updated = book_at_version(2)
            beats = updated["script"]["beats"]
            assert [b["title"] for b in beats] == ["Type", "Grid", "Colour"], beats
            assert {b["title"]: b["id"] for b in beats} == ids
            assert {b["title"]: b["shots"] for b in beats} == shots
            assert updated["sources"]["script.md"] == hashlib.sha256(script.read_bytes()).hexdigest()
            assert updated["script"]["brief"] == saved["script"]["brief"]
            lines = {b["title"]: b["line"] for b in beats}
            assert lines == {"Type": "Incoming type wording.", "Grid": "Start with a shared left edge.", "Colour": "Repeat a single accent."}, lines
            assert script.read_text() == reordered
            previous = updated["previous_script"]
            snapshot = book.with_suffix(".script-history") / (previous + ".json")
            snapshot_bytes = snapshot.read_bytes()
            assert hashlib.sha256(snapshot_bytes).hexdigest() == previous
            old = json.loads(snapshot_bytes)["snapshot"]
            assert old["script"] == saved["script"] and old["sources"] == saved["sources"]
            assert not updated["history"]
            check_private()
        print("PASS: Markdown script preview, cancel, stale refusal, save, restart and reorder with stable IDs")
    elif a.footage:
        import struct
        project = root / "project-first"
        video = project / "cut.mp4"
        original_video = video.read_bytes()
        original_hash = hashlib.sha256(original_video).hexdigest()
        books = root / "qt/workbenches/publisher/example.youtube.publisher"
        book, = books.glob("*.authoring.json")
        initial = json.loads(book.read_text())
        release_files = {p.name: p.read_bytes() for p in books.glob("*.json") if p != book}

        def wait_label(label, name, timeout=30):
            deadline = time.monotonic() + timeout
            while time.monotonic() < deadline:
                image = shot(name)
                pos = locate(label, image)
                if pos:
                    return image, pos
            raise AssertionError(f"Missing {label!r} in {image}")

        def wait_book(version):
            deadline = time.monotonic() + 20
            while time.monotonic() < deadline:
                data = json.loads(book.read_text())
                if data["version"] == version:
                    return data
                time.sleep(.2)
            raise AssertionError(f"Expected book version {version}: {data['version']}")

        def private():
            assert source.read_bytes() == original
            assert not server.streams, "Unexpected provider request"
            assert {p.name: p.read_bytes() for p in books.glob("*.json") if p != book} == release_files

        click("Files", "files-tab")
        def type_text(text):
            for c in text:
                ui.key({".": "period", "-": "minus", " ": "space"}.get(c, c))
                time.sleep(.02)
        ui.click(1030, 266); type_text("cut.mp4")
        ui.click(1030, 314); type_text("cut.srt")
        click("Prepare locally", "before-prepare")
        time.sleep(4)
        click("Script & shots", "script-tab")
        click("Link footage", "link-footage")
        linked = shot("footage-default")
        require(linked, "370x550+935+230", "cut.mp4")
        assert "12000ms" in crop_text(linked, "370x550+935+230").replace(" ", "")
        click("Preview range", "before-range-preview")
        image, pos = wait_label("Use this range", "range-preview")
        require(image, "370x650+935+200", "First frame")
        require(image, "350x200+945+445", "Grid", "Start with a shared left edge.")
        ui.click(*pos)
        time.sleep(.7)
        click("Captured", "capture-status")
        # A changed draft exposes Save above the scrolling shot controls.
        click("Save reviewed script", "save-footage")
        saved = wait_book(initial["version"] + 1)
        first = saved["script"]["beats"][0]
        original_first = initial["script"]["beats"][0]
        assert first["id"] == original_first["id"]
        shot_data, = first["shots"]
        assert shot_data["id"] == original_first["shots"][0]["id"]
        assert shot_data["status"] == "Captured"
        assert shot_data["footage"] == {"path": "cut.mp4", "hash": original_hash, "start_ms": 0, "end_ms": 12000}
        private()

        env = dict(HOME=str(root), PATH=os.environ["PATH"], DISPLAY=display,
                   QT_CODING_AGENT_DIR=str(root / "qt"), XDG_RUNTIME_DIR=str(root),
                   WGPU_BACKEND="vulkan")
        os.kill(server.app_pid, signal.SIGTERM)
        time.sleep(1)
        with child([a.binary.resolve(), "--cwd", project, "--no-extensions"], cwd=root, env=env) as reopened:
            ui = Desktop(ui.d, window(display, reopened))
            time.sleep(2)
            restarted = shot("footage-restarted")
            if not locate("Script & shots", restarted):
                click("Develop", "restart-layout-menu")
                click("Show panel", "restart-show-panel")
                click("YouTube Publisher", "restart-publisher-tab")
            click("Script & shots", "restart-script-tab")
            click("View footage", "reopened-view-footage")
            viewed = shot("footage-reopened")
            require(viewed, "370x600+935+180", "Linked", "cut.mp4", "Remove range")
            # Append a valid MP4 free box. The video remains readable but its
            # byte revision changes, so the saved attachment must not preview it.
            changed_video = original_video + struct.pack(">I4s", 8, b"free")
            video.write_bytes(changed_video)
            click("Preview range", "stale-footage-preview")
            deadline = time.monotonic() + 30
            while time.monotonic() < deadline:
                refused = shot("footage-stale-refusal")
                if "footage changed" in crop_text(refused, "380x700+925+100"):
                    break
            else:
                raise AssertionError(f"Changed footage was not refused: {refused}")
            assert json.loads(book.read_text()) == saved
            assert video.read_bytes() == changed_video
            click("Remove range", "remove-footage")
            click("Save reviewed script", "save-removed-range")
            removed = wait_book(saved["version"] + 1)
            after = removed["script"]["beats"][0]
            assert after["id"] == first["id"]
            assert after["shots"][0]["id"] == shot_data["id"]
            assert after["shots"][0]["status"] == "Captured"
            assert not after["shots"][0].get("footage")
            assert video.read_bytes() == changed_video
            private()
        print("PASS: shot footage preview, capture, restart, stale refusal and removal")
    elif a.cut_fixture:
        shot("publisher")
        click("Files", "files-tab")
        shot("files")
        def type_text(text):
            for c in text:
                ui.key({".":"period", "-":"minus", " ":"space"}.get(c,c))
                time.sleep(.02)
        ui.click(1030,266); type_text("cut.mp4")
        ui.click(1030,314); type_text("cut.srt")
        click("Prepare locally", "before-prepare")
        time.sleep(4)
        shot("prepared")
        click("Final-cut review", "cut-tab")
        shot("cut-review")
        review = out / "cut-review.png"
        require(review, "370x320+935+290", "Missing required shot", "Title card", "cut.srt")
        links = [r for r in words(review)
                 if r["text"].strip().lower() == "cut.srt"
                 and int(r["left"]) > 930 and int(r["top"]) > 280]
        assert links, f"Saved cut source link not found: {review}"
        link = min(links, key=lambda r: int(r["top"]))
        ui.click(int(link["left"]) + int(link["width"]) // 2,
                 int(link["top"]) + int(link["height"]) // 2)
        time.sleep(1)
        opened = shot("cut-source-open")
        require(opened, "640x600+280+185", "Give the title room to lead.", "Repeat a single accent.")
        require(opened, "370x320+935+290", "Missing required shot", "Title card")
        assert source.read_bytes() == original
        assert not server.streams, "Unexpected provider request"
        print("PASS final-cut source opens saved cut.srt and shows missing required shot")
    else:
        click("Script & shots", "script-tab")
        shot("beat-list")
        ui.click(1040, 295)  # 2 · Type
        time.sleep(.7)
        click("Required", "type-before-required")
        shot("required-type")
        # Save the required flag before checking the saved-source action.
        click("Save reviewed script", "save-required")
        time.sleep(1.2)
        required = shot("required-saved")
        require(required, "370x500+935+300", "Required", "To check")
        click("To check · 1", "expand-checks")
        shot("checks-expanded")
        ui.click(969, 318)  # Grid after the saved notice reflows the controls
        time.sleep(.6)
        # The header's open state persists across beat selection.
        image = shot("expand-grid-checks")
        if "missing shot" not in crop_text(image, "390x880+930+0"):
            click("To check · 1", "open-grid-checks")
        image = shot("grid-checks-open")
        issue = [r for r in words(image) if r["text"].lower() == "missing"
                 and int(r["left"]) > 930 and int(r["top"]) > 500]
        assert len(issue) == 1, image
        ui.click(int(issue[0]["left"]) - 38,
                 int(issue[0]["top"]) + int(issue[0]["height"]) // 2)
        time.sleep(1)
        selected = shot("issue-selected")
        require(selected, "370x180+935+335", "Type", "Give the title room to lead.")
        click("Captured", "mark-captured")
        shot("captured")
        click("Save reviewed script", "save-captured")
        time.sleep(1.2)
        captured = shot("captured-saved")
        assert "Missing shot" not in crop_text(captured, "370x500+935+300")
        click("Open source", "before-open")
        opened = shot("source-open")
        require(opened, "640x600+280+185", "Give the title room to lead.", "Repeat a single accent.")
        require(opened, "370x430+935+150", "Give the title room to lead.", "Project source")
        click("YouTube Publisher", "return-publisher")
        returned = shot("returned")
        require(returned, "370x430+935+150", "Give the title room to lead.", "Project source")
        assert source.read_bytes() == original
        # Close the source tab so refusal cannot be confused with a previously open buffer.
        ui.click(355, 106)
        time.sleep(.7)
        source.write_bytes(original + b"\n")
        click("Open source", "before-stale")
        refused = shot("stale-refusal")
        require(refused, "640x100+280+80", "Cannot open script source", "Script source changed")
        require(refused, "370x430+935+150", "Give the title room to lead.")
        assert source.read_bytes() == original + b"\n"
        assert not server.streams, "Unexpected provider request"
        # Restore the source revision, reopen, and ensure a dirty editor is never replaced.
        source.write_bytes(original)
        shot("restored-source")
        ui.click(990, 539)  # Open source, below Project source
        time.sleep(.8)
        time.sleep(.9)
        ui.click(550, 405)
        ui.key("End", "Control_L")
        ui.key("x")
        time.sleep(.7)
        dirty = shot("dirty-editor")
        require(dirty, "550x30+770+850", "Unsaved changes")
        shot("dirty-open")
        ui.click(990, 539)
        refused_dirty = shot("dirty-refusal")
        require(refused_dirty, "640x100+280+80", "Editor source changed")
        assert source.read_bytes() == original
        assert not server.streams
        print("PASS: required-shot issue returned to Type, captured status saved; source opened, stale and dirty sources refused")
