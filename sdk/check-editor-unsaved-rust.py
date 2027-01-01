#!/usr/bin/env python3
"""Verify unsaved Rust reference/definition navigation on private Xvfb."""
import argparse
from contextlib import ExitStack
import csv
from http.server import ThreadingHTTPServer
import io
import json
import mmap
import os
import re
from pathlib import Path
import shutil
import subprocess as sp
import tempfile
import threading
import time

from qt_novelist import copy
from qt_xvfb import Desktop, X, XT, child, fingerprint, private_display, window


def check(binary, out, require_visible=False, viewport=False, scroll_away=False, streams=False, trace_edits=False):
    if out.exists() and any(out.iterdir()):
        raise RuntimeError("Choose an empty output directory to keep each run's evidence separate")
    if viewport:
        with binary.open("rb") as executable, mmap.mmap(executable.fileno(), 0, access=mmap.ACCESS_READ) as data:
            if data.find(b"QT_EDITOR_VIEWPORT") < 0:
                raise RuntimeError("--viewport requires the editor-load-probe build")
    analyzer = shutil.which("rust-analyzer")
    if not analyzer:
        raise RuntimeError("rust-analyzer is required on PATH")
    version = sp.check_output([analyzer, "--version"], text=True).strip()
    out.mkdir(parents=True, exist_ok=True)
    with (tempfile.TemporaryDirectory(prefix="qt-unsaved-rust-") as tmp,
          private_display(60) as (display, d), ExitStack() as stack):
        root = Path(tmp)
        home, project = root / "agent", root / "project-first"
        server = None
        stderr = None
        if streams:
            from qt_rust_timings import editor as helpers, measure, finish

            server = stack.enter_context(ThreadingHTTPServer(("127.0.0.1", 0), helpers["Stream"]))
            server.streams = []
            server.finish = threading.Event()
            threading.Thread(target=server.serve_forever, daemon=True).start()
            stack.callback(server.shutdown)
            stack.callback(server.finish.set)
            home = helpers["fixture"](root, server.server_port, b"")
            (project / "article.md").unlink()
            icd = Path("/usr/share/vulkan/icd.d/nvidia_icd.json").resolve(strict=True)
            stderr = stack.enter_context((root / "qt.log").open("wb"))
            stack.callback(shutil.copyfile, root / "qt.log", out / "qt.log")
        else:
            home.mkdir()
        (project / "src").mkdir(parents=True)
        (project / "Cargo.toml").write_text('[package]\nname = "navigation_fixture"\nversion = "0.1.0"\nedition = "2021"\n')
        (project / "src/lib.rs").write_text("pub mod a;\npub mod b;\n")
        a = project / "src/a.rs"
        b = project / "src/b.rs"
        original = "use crate::b::beacon;\n" + "".join(
            f"// padding {i:03d} keeps the call below the viewport\n" for i in range(90)
        ) + "pub fn run() {\n    \n}\n"
        a.write_text(original)
        b.write_text("pub fn beacon() -> i32 { 42 }\n")
        originals = {p: p.read_bytes() for p in project.rglob("*.rs")}
        env = dict(HOME=tmp, PATH=os.environ["PATH"], DISPLAY=display,
                   QT_CODING_AGENT_DIR=str(home), XDG_RUNTIME_DIR=tmp,
                   WGPU_BACKEND="vulkan", PI_OFFLINE="1", CARGO_NET_OFFLINE="true")
        if viewport:
            env["QT_EDITOR_VIEWPORT"] = "1"
        if trace_edits:
            env["QT_EDITOR_EDITS"] = "1"
            env["QT_EDITOR_VIEWPORT_TRACE"] = "1"
        if streams:
            env.update(QT_EDITOR_TIMINGS="1", QT_FRAME_TIMINGS="1",
                       QT_EDITOR_PHASES="1", QT_EDITOR_PENDING="1",
                       VK_DRIVER_FILES=str(icd))
        for key in ("CARGO_HOME", "RUSTUP_HOME", "LD_LIBRARY_PATH"):
            if key in os.environ:
                env[key] = os.environ[key]
        with child([binary, "--cwd", project], env=env, cwd=project, stderr=stderr) as app:
            ui = Desktop(d, window(display, app))
            driver = None
            if streams:
                driver = helpers["verify_driver"]("nvidia", icd, app.pid)
                driver["binary_sha256"] = fingerprint(binary)

            def shot(name):
                time.sleep(.8)
                path = out / (name + ".png")
                sp.run(["import", "-display", display, "-window", hex(ui.win), path], check=True)
                return path

            def words(path):
                data = sp.check_output(["tesseract", path, "stdout", "--psm", "11", "tsv"],
                                       text=True, stderr=sp.DEVNULL)
                return [r for r in csv.DictReader(io.StringIO(data), delimiter="\t") if r["text"].strip()]

            def norm(s):
                return "".join(c for c in s.lower() if c.isalnum())

            def text(path):
                return " ".join(r["text"] for r in words(path))

            def crop_text(path, geometry):
                crop = sp.check_output(["convert", path, "-crop", geometry, "-resize", "300%", "png:-"])
                return sp.check_output(["tesseract", "stdin", "stdout", "--psm", "6"],
                                       input=crop, stderr=sp.DEVNULL).decode()

            def visible_call(path):
                # Exclude the result rows above the source viewport. Search
                # only source pixels, not the breadcrumb or reference labels.
                for y in (310, 450, 590, 680):
                    if "beacon" in crop_text(path, f"630x165+282+{y}").lower():
                        return
                raise AssertionError(f"Unsaved call scrolled out of the source viewport: {path}")

            def find(path, label):
                rows = words(path)
                target = norm(label)
                for i in range(len(rows)):
                    for n in range(1, 5):
                        part = rows[i:i+n]
                        if len(part) != n:
                            continue
                        if max(int(r["top"]) for r in part) - min(int(r["top"]) for r in part) > 18:
                            continue
                        if norm(" ".join(r["text"] for r in part)) == target:
                            return (int(part[0]["left"]) + int(part[0]["width"])//2,
                                    int(part[0]["top"]) + int(part[0]["height"])//2)
                raise AssertionError(f"Missing {label!r} in {path}: {text(path)}")

            def key(k, modifier=None):
                # Keep modifiers down across the key event on fast XTest hosts.
                if not modifier:
                    ui.key(k)
                else:
                    code = X.XKeysymToKeycode(d, X.XStringToKeysym(modifier.encode()))
                    XT.XTestFakeKeyEvent(d, code, 1, 0)
                    X.XFlush(d)
                    time.sleep(.1)
                    ui.key(k)
                    time.sleep(.1)
                    XT.XTestFakeKeyEvent(d, code, 0, 0)
                    X.XFlush(d)
                time.sleep(.15)

            time.sleep(6)
            key("p", "Control_L")
            for c in "a.rs":
                key("period" if c == "." else c)
            shot("file-picker")
            key("Return")
            time.sleep(2)
            if streams:
                helpers["start_streams"](ui, server)
                if len(server.streams) != 2 or not all(len(s) >= 2 for s in server.streams):
                    raise RuntimeError("Two local streams must be active before editing")
                ui.click(600, 550)
                time.sleep(.5)
            key("End", "Control_L")
            key("Up")
            key("Up")
            key("End")
            for c in "beacon":
                key(c)
            key("9", "Shift_L")
            key("0", "Shift_L")
            key("semicolon")
            # Caret is after the semicolon. Move to the identifier.
            for _ in range(3):
                key("Left")
            edited = shot("unsaved-call")
            # The call is at the bottom of a scrolled viewport. OCR the
            # enlarged source crop, since syntax colors confuse full-window OCR.
            crop = sp.check_output(["convert", edited, "-crop", "630x95+282+740",
                                    "-resize", "300%", "png:-"])
            visible = sp.check_output(["tesseract", "stdin", "stdout", "--psm", "6"],
                                      input=crop, stderr=sp.DEVNULL).decode()
            assert "beacon" in visible.lower(), visible
            colors = sp.check_output(["convert", edited, "-crop", "630x65+282+765",
                                      "-format", "%c", "histogram:info:-"], text=True)
            assert "#DFADF7" in colors and "#95E6CC" in colors, "Rust syntax colors missing"
            assert all(p.read_bytes() == data for p, data in originals.items())
            # Capture the caret's exact adjacent character without changing the buffer.
            key("Left", "Shift_L")
            assert copy(ui, display) == "n"
            key("Right")
            timings = None
            if streams:
                if trace_edits:
                    active = b"qt editor viewport layout active" in (root / "qt.log").read_bytes()
                    if active != viewport:
                        raise RuntimeError("Unexpected editor backend during mutation trace")
                timings = measure(ui, root, server, out, trace_edits=trace_edits)
                if trace_edits:
                    timings["viewport_confirmed_active"] = active
                if len(server.streams) != 2 or server.finish.is_set():
                    raise RuntimeError("Both streams must remain active during navigation")
            key("F12", "Shift_L")
            deadline = time.monotonic() + 60
            while True:
                refs = shot("references")
                content = text(refs)
                if "beacon" in content.lower() and "b.rs" in norm(content).replace("rs", ".rs"):
                    break
                if time.monotonic() > deadline:
                    raise AssertionError(f"References not found: {content}")
                time.sleep(1)
            # The import also names beacon. Require the distinct unsaved
            # call on line 93 and the declaration in b.rs.
            rows = crop_text(refs, "640x100+282+190")
            compact = norm(rows)
            assert "ars935" in compact and "brs18" in compact and "beacon" in compact, rows
            if require_visible:
                visible_call(refs)
            assert all(p.read_bytes() == data for p, data in originals.items())
            key("F12")
            deadline = time.monotonic() + 60
            while True:
                definitions = shot("definition-results")
                rows = crop_text(definitions, "640x40+282+190")
                if "brs18" in norm(rows) and "beacon" in norm(rows):
                    break
                if time.monotonic() > deadline:
                    raise AssertionError(f"Definition not found: {rows}")
                time.sleep(1)
            if require_visible:
                visible_call(definitions)
            ui.click(390, 208)
            destination = shot("definition")
            assert "beacon" in text(destination).lower() and "b.rs" in norm(text(destination)).replace("rs", ".rs"), text(destination)
            ui.click(*find(destination, "Back"))
            restored = shot("back")
            if require_visible:
                visible_call(restored)
            restored_source = crop_text(restored, "630x95+282+740") if not require_visible else ""
            if not require_visible:
                assert "beacon" in restored_source.lower(), restored_source
            colors = sp.check_output(["convert", restored, "-crop", "630x500+282+320",
                                      "-format", "%c", "histogram:info:-"], text=True)
            assert "#DFADF7" in colors and "#95E6CC" in colors, "Restored syntax colors missing"
            key("Left", "Shift_L")
            assert copy(ui, display) == "n", "Caret was not restored at the end of beacon"
            key("Right")
            assert all(p.read_bytes() == data for p, data in originals.items())
            if scroll_away:
                # Move the viewport without moving the insertion point. A
                # subsequent lookup must not pull the caret back into view.
                XT.XTestFakeMotionEvent(d, -1, 600, 550, 0)
                X.XFlush(d)
                time.sleep(.15)
                for _ in range(8):
                    XT.XTestFakeButtonEvent(d, 4, 1, 0)
                    XT.XTestFakeButtonEvent(d, 4, 0, 0)
                    X.XFlush(d)
                    time.sleep(.05)
                away = shot("scroll-away")
                def markers(path):
                    source = crop_text(path, "630x500+282+320")
                    assert "beacon" not in source.lower(), source
                    found = {int(n) for n in re.findall(r"padding\s+\W?(\d{2,3})", source, re.I)}
                    assert len(found) >= 5, source
                    return found
                prior = markers(away)
                key("F12", "Shift_L")
                deadline = time.monotonic() + 60
                while True:
                    result = shot("scroll-away-references")
                    rows = norm(crop_text(result, "640x100+282+190"))
                    if "ars935" in rows and "brs18" in rows:
                        break
                    if time.monotonic() > deadline:
                        raise AssertionError(f"Scrolled references missing: {rows}")
                    time.sleep(1)
                after = markers(result)
                assert len(prior & after) >= 5, (prior, after)
            # Select the complete buffer only after the viewport/caret check.
            key("a", "Control_L")
            actual = copy(ui, display)
            expected = original.replace("    \n", "    beacon();\n")
            assert actual == expected, "Restored draft differs from expected source"
            if streams:
                if len(server.streams) != 2 or server.finish.is_set():
                    raise RuntimeError("Both streams must remain active until navigation completes")
                timings.update(finish(root, server))
            (out / "observations.json").write_text(json.dumps({
                "binary_sha256": fingerprint(binary), "rust_analyzer": version,
                "references_include_unsaved_call_and_declaration": True,
                "definition_opened": True, "back_restored_draft_and_caret": True,
                "disk_unchanged": True, "visible_after_results_checked": require_visible, "viewport_requested": viewport, "manual_scroll_preserved": True if scroll_away else None,
                "streaming_timings": timings, "driver": driver,
            }, indent=2) + "\n")
    print("PASS unsaved Rust references, definition and Back")


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("binary", type=Path)
    p.add_argument("output", type=Path)
    p.add_argument("--require-visible", action="store_true")
    p.add_argument("--viewport", action="store_true")
    p.add_argument("--scroll-away", action="store_true")
    p.add_argument("--streams", action="store_true")
    p.add_argument("--trace-edits", action="store_true",
                   help="Require one actual document revision per timed key on Linux")
    args = p.parse_args()
    if args.trace_edits and not args.streams:
        p.error("--trace-edits needs --streams")
    check(args.binary.resolve(strict=True), args.output.resolve(), args.require_visible, args.viewport, args.scroll_away, args.streams, args.trace_edits)
