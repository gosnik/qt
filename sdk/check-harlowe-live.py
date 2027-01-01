"""Verify Harlowe input and delayed changes in a private Xvfb Write player."""
import argparse
import csv
import io
import json
import os
from pathlib import Path
import re
import statistics
import subprocess as sp
import tempfile
import time

from qt_xvfb import Desktop, X, XT, child, fingerprint, private_display, window


def parse_timing(text):
    match = re.search(r"TIMING\s+(\d+)\s+(\d+)\s+DOWN\s+(\d+)\s+(\d+)\s+(\d+)"
                      r"\s+MOVE\s+(\d+)\s+(\d+)\s+(\d+)"
                      r"\s+UP\s+(\d+)\s+(\d+)\s+(\d+)", text)
    return list(map(int, match.groups())) if match else None


def valid_clocks(values):
    if not values:
        return False
    events = [values[2:5], values[5:8], values[8:11]]
    # Both clocks share the performance time origin. Rounded timestamps
    # can differ by a millisecond at the boundary.
    return (all(handler >= event - 1 for event, handler, _ in events)
            and all(a[0] <= b[0] and a[1] <= b[1] for a, b in zip(events, events[1:])))


def clock_pixels(frame):
    """Decode the same 11 integers printed in the fixture's visible status."""
    from PIL import Image
    with Image.open(frame) as image:
        rgb = image.convert("RGB")
        # Only the fixture clock has a magenta border in this area.
        points = [(x, y) for y in range(440, 810, 2) for x in range(620, 1000, 2)
                  if rgb.getpixel((x, y)) == (255, 0, 255)]
        if not points:
            return None
        xs, ys = zip(*points)
        left, top = min(xs), min(ys)
        dx, dy = (max(xs) - left + 2) / 26, (max(ys) - top + 2) / 15
        if min(dx, dy) < 3:
            return None
        rows = []
        for y in range(13):
            value = 0
            for x in range(24):
                pixel = rgb.getpixel((int(left + (x + 1.5)*dx), int(top + (y + 1.5)*dy)))
                if pixel not in ((255, 255, 255), (0, 0, 0)):
                    return None
                value = (value << 1) | (pixel[0] == 255)
            rows.append(value)
        if rows[0] == 0xaaaaaa and rows[-1] == sum(rows[1:-1]) % (1 << 24):
            return rows[1:-1]
    return None


def read_timing(frame):
    values = clock_pixels(frame)
    if valid_clocks(values):
        return values, json.dumps(values), "visible clock grid"
    crop = sp.check_output(["convert", frame, "-crop", "730x640+270+180",
                            "+repage", "-resize", "200%", "png:-"])
    text = sp.check_output(["tesseract", "stdin", "stdout", "--psm", "6"],
                           input=crop, stderr=sp.DEVNULL).decode()
    values = parse_timing(text)
    if valid_clocks(values):
        events = [values[2:5], values[5:8], values[8:11]]
        if all(abs(handler - event) <= 2 for event, handler, _ in events):
            return values, text, "full"
    # A large handler delay can be real. Re-read the calibrated status
    # lines at pixel-preserving scale rather than imposing a latency limit.
    lines = []
    for y, height in ((642, 18), (659, 18), (676, 18), (692, 20)):
        crop = sp.check_output(["convert", frame, "-crop", f"250x{height}+414+{y}",
                                "+repage", "-filter", "point", "-resize", "600%", "png:-"])
        line = sp.check_output(["tesseract", "stdin", "stdout", "--psm", "7",
                                "-c", "tessedit_char_whitelist=ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789 "],
                               input=crop, stderr=sp.DEVNULL).decode().strip()
        lines.append(line)
    reread = "\n".join(lines)
    reread_values = parse_timing(reread)
    evidence = text + "\nLINE OCR:\n" + reread
    if valid_clocks(reread_values):
        return reread_values, evidence, "lines"
    # Tight line crops can turn zeroes into sixes. Require two independent
    # scale readings of the intact clock panel before using this fallback.
    if not valid_clocks(values):
        readings = []
        for scale in (300, 400):
            crop = sp.check_output(["convert", frame, "-crop", "243x78+412+640",
                                    "+repage", "-resize", f"{scale}%", "png:-"])
            panel = sp.check_output(["tesseract", "stdin", "stdout", "--psm", "6"],
                                    input=crop, stderr=sp.DEVNULL).decode()
            evidence += f"\nPANEL {scale}:\n" + panel
            readings.append(parse_timing(panel))
        if readings[0] == readings[1] and valid_clocks(readings[0]):
            return readings[0], evidence, "panel"
    # A line crop can itself merge digits. Keep a clock-consistent full
    # reading if the alternate is unusable, and retain both OCR texts.
    return (values if valid_clocks(values) else None), evidence, "full-fallback"


def sustained_metrics(record):
    samples = record["samples"]
    duration = record["seconds"] * 1000
    changes = [b[0] for a, b in zip(samples, samples[1:]) if a[1] != b[1]]
    boundaries = [0, *changes, duration]
    gaps = [b - a for a, b in zip(boundaries, boundaries[1:])]
    return {
        "duration_ms": duration, "samples": len(samples), "changes": len(changes),
        "changes_per_10s": [sum(t <= at < t + 10000 for at in changes)
                            for t in range(0, duration, 10000)],
        "max_change_gap_ms": round(max(gaps), 2),
        "max_probe_gap_ms": round(max(b[0] - a[0] for a, b in zip(samples, samples[1:])), 2),
    }


def check(binary, cli, output, reveal=False, live=True, hold=False, cancel=False, drag=False, timing=False, wheel=False, continuous=False, keyboard=False, sustained=False):
    output.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory() as tmp, private_display(60) as (display, d):
        home = Path(tmp, "home")
        project = Path(tmp, "project-first")
        home.mkdir()
        project.mkdir()
        original = Path("crates/qt-novel/tests/fixtures/harlowe-roundtrip.twee").read_text()
        old = '(set: _threshold to 2)'
        new = '(set: _threshold to 2)(after: 12s)[Live beacon arrived.]'
        assert original.count(old) == 1
        story = project / "bracken.twee"
        if keyboard:
            original = original.replace(
                "The harbour is quiet.",
                '<div style="height:910px">Signal station</div>\n'
                '<input type="text" placeholder="Beacon name" id="beacon-name" '
                'style="background:white;color:black;font:24px sans-serif;width:240px;padding:8px">\n'
                '<div id="echo" style="font:22px sans-serif">Awaiting name</div>\n<div style="height:800px"></div>',
            )
            original += """
:: Keyboard instrument [script]
let blockFirstInsert = true;
document.addEventListener("beforeinput", event => {
  if (event.target.id === "beacon-name" && blockFirstInsert) {
    blockFirstInsert = false;
    event.preventDefault();
    document.getElementById("echo").textContent = "Entry declined";
  }
});
document.addEventListener("input", event => {
  if (event.target.id === "beacon-name")
    document.getElementById("echo").textContent = "Received " + event.target.value;
});
document.addEventListener("keydown", event => {
  if (event.target.id === "beacon-name" && event.key === "Enter")
    document.getElementById("echo").textContent =
      event.target.value === "North" ? "Beacon confirmed" : "Wrong name";
});
"""
            source = original.encode()
        elif wheel:
            original = original.replace(
                "The harbour is quiet.",
                "Wheel top marker.\n" + "\n".join(
                    f"\nWheel passage line {i:02d} beside the harbour." for i in range(16)
                ) + '\n<button id="wheel-beacon" style="font-size:22px;padding:6px">Wheel beacon</button>\n'
                '<p id="wheel-status">Wheel ready</p>\n' + "\n".join(
                    f"\nHarbour margin line {i:02d}." for i in range(20)
                ),
            )
            original += """
:: Wheel instrument [script]
document.addEventListener('click', event => {
  if (event.target.id !== 'wheel-beacon') return;
  document.getElementById('wheel-status').textContent = 'Wheel complete';
});
"""
            source = original.encode()
        elif hold:
            assert not reveal and live
            # Native story script is reviewed with the same Play request as the
            # rest of this disposable story. It observes only this control.
            original = original.replace(
                "The harbour is quiet.",
                'The harbour is quiet.\n<button id="hold-beacon">Hold beacon</button>\n'
                '<p id="beacon-status">Beacon ready</p>',
            )
            original += """
:: Hold instrument [script]
let beaconTimer = null;
let beaconHeld = false;
document.addEventListener('pointerdown', event => {
  if (event.target.id !== 'hold-beacon') return;
  beaconHeld = false;
  beaconTimer = setTimeout(() => {
    beaconHeld = true;
    const status = document.getElementById('beacon-status');
    if (status) status.textContent = 'Beacon held';
  }, 1200);
});
document.addEventListener('pointerup', () => {
  if (beaconTimer === null) return;
  clearTimeout(beaconTimer);
  beaconTimer = null;
  const status = document.getElementById('beacon-status');
  if (status) status.textContent = beaconHeld ? 'Beacon complete' : 'Beacon early';
});
"""
            if drag:
                original = original[:original.index(":: Hold instrument [script]")]
                original += """
:: Drag instrument [script]
let dragStart = null;
let dragMoved = false;
document.addEventListener('pointerdown', event => {
  if (event.target.id !== 'hold-beacon' || event.button !== 0) return;
  dragStart = event.clientX;
  dragMoved = false;
});
document.addEventListener('pointermove', event => {
  if (dragStart === null || !(event.buttons & 1)) return;
  if (Math.abs(event.clientX - dragStart) >= 25) dragMoved = true;
});
document.addEventListener('pointerup', event => {
  if (dragStart === null) return;
  const status = document.getElementById('beacon-status');
  if (status) status.textContent = dragMoved ? 'Drag complete' : 'Drag missing';
  dragStart = null;
});
"""
            if timing:
                original = original[:original.index(":: Drag instrument [script]")]
                original += """
:: Timing instrument [script]
let timingSequence = 0;
let timingDown = null;
let timingMove = null;
let timingMoves = 0;
const stamp = event => [Math.round(event.timeStamp), Math.round(performance.now()), Math.round(event.clientX)];
document.addEventListener('pointerdown', event => {
  if (event.target.id !== 'hold-beacon' || event.button !== 0) return;
  timingDown = stamp(event);
  timingMove = null;
  timingMoves = 0;
});
document.addEventListener('pointermove', event => {
  if (!timingDown || !(event.buttons & 1)) return;
  timingMoves++;
  if (!timingMove && Math.abs(event.clientX - timingDown[2]) >= 25) timingMove = stamp(event);
});
document.addEventListener('pointerup', event => {
  if (!timingDown) return;
  const up = stamp(event);
  const status = document.getElementById('beacon-status');
  if (status) {
    // Repeat the printed clocks in a fixed grid so OCR errors cannot
    // substitute one digit for another. Never query the private browser.
    let panel = document.getElementById('clock-grid');
    if (!panel) {
      panel = document.createElement('canvas');
      panel.id = 'clock-grid';
      panel.width = 156;
      panel.height = 90;
      panel.style.cssText = 'position:fixed;right:8px;top:12px;z-index:9999;pointer-events:none;';
      document.body.appendChild(panel);
    }
    const ctx = panel.getContext('2d');
    ctx.fillStyle = '#f0f';
    ctx.fillRect(0,0,156,90);
    const words = [timingSequence + 1, timingMoves, ...timingDown, ...(timingMove || [0,0,0]), ...up];
    const checksum = words.reduce((a,b)=>a+b, 0);
    [0xaaaaaa, ...words, checksum].forEach((word, y) => {
      for (let x=0; x<24; x++) {
        ctx.fillStyle = word & (1 << (23-x)) ? 'white' : 'black';
        ctx.fillRect(6*(x+1),6*(y+1),6,6);
      }
    });
    status.style.cssText = 'white-space:pre;font:bold 16px monospace;color:black;background:white;line-height:1.1';
    status.textContent = [
      'TIMING ' + (++timingSequence) + ' ' + timingMoves,
      'DOWN ' + timingDown.join(' '),
      'MOVE ' + (timingMove || [0, 0, 0]).join(' '),
      'UP ' + up.join(' ')
    ].join('\\n');
  }
  timingDown = null;
});
"""
            source = original.encode()
        elif continuous:
            original = original.replace(
                "The harbour is quiet.",
                '<div id="qt-continuous-marker" style="position:fixed;left:8px;top:8px;z-index:9999;pointer-events:none;width:32px;height:32px;background:#f0f"></div>\nThe harbour is quiet.')
            original += """
:: Continuous instrument [script]
let qtFrame = 0;
function qtAnimate() {
  const e = document.getElementById('qt-continuous-marker');
  if (e) e.style.backgroundColor = 'rgb(255,0,' + (128 + qtFrame++ % 128) + ')';
  requestAnimationFrame(qtAnimate);
}
requestAnimationFrame(qtAnimate);
"""
            source = original.encode()
        else:
            source = (original if reveal else original.replace(old, new)).encode()
        story.write_bytes(source)
        env = dict(HOME=tmp, PATH=os.environ["PATH"], DISPLAY=display,
                   QT_CODING_AGENT_DIR=str(home), XDG_RUNTIME_DIR=tmp,
                   WGPU_BACKEND="vulkan", PI_OFFLINE="1")

        def workbench(*args):
            return sp.check_output([cli, "workbench", *args], cwd=project,
                                   env=env, text=True).strip()

        package = Path(tmp, "novelist.wspkg")
        pin = workbench("pack", Path("examples/workbenches/novelist").resolve(), package)
        workbench("install", package, pin)
        workbench("enable", pin)
        workbench("activate", pin, "graph.story.read", "layout.compose", "manuscript.ui")
        with child([binary, "--cwd", project, "--no-extensions"], cwd=project, env=env) as app:
            ui = Desktop(d, window(display, app))
            time.sleep(2)

            def shot(name):
                path = output / (name + ".png")
                sp.run(["import", "-display", display, "-window", hex(ui.win), path], check=True)
                return path

            def words(path):
                data = sp.check_output(["tesseract", path, "stdout", "--psm", "11", "tsv"],
                                       text=True, stderr=sp.DEVNULL)
                return [r for r in csv.DictReader(io.StringIO(data), delimiter="\t")
                        if r["text"].strip()]

            def norm(s):
                return "".join(c for c in s.lower() if c.isalnum())

            def press(name, phrase, min_x=0, max_x=1320, settle=False):
                tokens = [norm(t) for t in phrase.split()]
                deadline = time.monotonic() + 25
                while time.monotonic() < deadline:
                    time.sleep(.8)
                    path = shot(name)
                    rows = [r for r in words(path) if min_x <= int(r["left"]) < max_x]
                    for i, row in enumerate(rows):
                        if [norm(r["text"]) for r in rows[i:i+len(tokens)]] == tokens:
                            x = int(row["left"]) + int(row["width"])//2
                            y = int(row["top"]) + int(row["height"])//2
                            if settle:
                                XT.XTestFakeMotionEvent(d, -1, x, y, 0)
                                X.XFlush(d)
                                time.sleep(2)
                            ui.click(x, y)
                            return
                raise AssertionError(f"Missing {phrase!r} in {path}")

            ui.key("k", "Control_L")
            time.sleep(.5)
            for char in "harlowe":
                ui.key(char)
                time.sleep(.04)
            ui.key("Return")
            time.sleep(1)
            ui.click(346, 155)
            time.sleep(1)
            ui.click(509, 214)
            press("play", "play from beginning")
            press("direct", "interact directly")
            if live:
                press("live", "live view", 270, 1000)
                time.sleep(1.5)
                deadline = time.monotonic() + 8
                retried = False
                while time.monotonic() < deadline:
                    active = shot("live-enabled")
                    visible = " ".join(norm(r["text"]) for r in words(active))
                    if "sampling visible changes" in visible:
                        break
                    if not retried:
                        press("live-retry", "live view", 270, 1000)
                        retried = True
                    time.sleep(1)
                else:
                    raise AssertionError(f"Live view did not enable: {active}")
                if continuous and timing:
                    press("continuous-control", "continuous", 270, 1000)
                    time.sleep(1)
                    active = shot("continuous-enabled")
                    assert "following motion" in " ".join(norm(r["text"]) for r in words(active))
                elif continuous:
                    from PIL import Image

                    def changed_for(name, seconds):
                        # On-demand and Live have different header heights. Find
                        # the fixture itself rather than measuring host UI changes.
                        time.sleep(.8)
                        path = shot(name)
                        with Image.open(path) as frame:
                            rgb = frame.convert("RGB")
                            found = []
                            for y in range(215, min(frame.height, 850), 3):
                                for x in range(280, 960, 3):
                                    r, g, b = rgb.getpixel((x, y))
                                    if r >= 250 and g < 5 and b >= 120:
                                        found.append((x, y))
                        assert len(found) > 15, (name, "missing animation marker")
                        x, y = (int(statistics.median(axis)) for axis in zip(*found))
                        start = time.monotonic()
                        samples = []
                        while time.monotonic() - start < seconds:
                            blue, green, red = ui.pixels(x, y, 1, 1)[:3]
                            assert red >= 250 and green < 5 and blue >= 120, (name, x, y, blue, green, red)
                            samples.append([round((time.monotonic() - start) * 1000, 2), blue])
                            time.sleep(1 / 60)
                        changes = sum(a[1] != b[1] for a, b in zip(samples, samples[1:]))
                        return dict(changes=changes, seconds=seconds, samples=samples, point=[x, y])

                    report = {"live": changed_for("live-motion", 3)}
                    for stage, seconds in (("continuous", 3), ("paused", 1.5), ("resumed", 3)):
                        press(stage + "-control", "continuous", 270, 1000)
                        report[stage] = changed_for(stage, seconds)
                    # The resumed projection is already active. Keep sampling
                    # the same marker without any pointer or keyboard activity.
                    if sustained:
                        report["sustained"] = changed_for("sustained", 180)
                    # Remove focus only on our private X server. Leave the
                    # story running and check for passive display updates.
                    X.XSetInputFocus(d, 0, 0, 0)
                    X.XSync(d, 0)
                    try:
                        report["unfocused"] = changed_for("unfocused", 1.5)
                    finally:
                        X.XSetInputFocus(d, ui.win, 2, 0)
                        X.XSync(d, 0)
                    report["refocused"] = changed_for("refocused", 3)
                    (output / "continuous-samples.json").write_text(json.dumps(report, indent=2) + "\n")
                    if sustained:
                        stats = sustained_metrics(report["sustained"])
                        (output / "sustained.json").write_text(json.dumps(stats, indent=2) + "\n")
                        print(stats, flush=True)
                        # Require visible progress throughout, not just a fast
                        # initial burst and a high aggregate.
                        assert all(40 < n <= 201 for n in stats["changes_per_10s"]), stats
                    counts = {name: row["changes"] for name, row in report.items()}
                    print(counts, flush=True)
                    assert 1 <= counts["live"] <= 13 and counts["paused"] == counts["unfocused"] == 0, counts
                    assert all(12 < counts[k] <= 61 for k in ("continuous", "resumed", "refocused")), counts
            if keyboard:
                def expect(name, phrase):
                    deadline = time.monotonic() + 9
                    while time.monotonic() < deadline:
                        time.sleep(.6)
                        path = shot(name)
                        visible = " ".join(norm(row["text"]) for row in words(path)
                                           if 270 <= int(row["left"]) < 1000)
                        if phrase in visible:
                            return visible
                    raise AssertionError(f"Missing {phrase!r} in {path}: {visible}")

                press("keys", "text and keys", 270, 1000)
                press("field", "text for focused control", 270, 1000)
                ui.key("n", "Shift_L")
                for c in "orthx":
                    ui.key(c)
                    time.sleep(.1)
                press("staged", "insert text", 270, 370)
                pending = expect("no-field", "select a text field")
                assert "north" in pending and "signal station" in pending, pending
                for n in range(2):
                    press(f"scroll-{n}", "scroll down", 270, 1000)
                    XT.XTestFakeMotionEvent(d, -1, 100, 400, 0)
                    X.XFlush(d)
                    time.sleep(.9)
                press("target", "beacon name", 270, 1000)
                expect("focused", "awaiting name")
                press("insert-first", "insert text", 270, 370)
                blocked = expect("blocked", "entry declined")
                assert "check the story field" in blocked and "north" in blocked, blocked
                press("retry", "insert text", 270, 370)
                accepted = expect("accepted", "received north")
                assert "text for focused control" in accepted, accepted
                press("edit", "backspace", 270, 1000)
                time.sleep(.9)
                press("submit", "enter", 270, 1000)
                expect("confirmed", "beacon confirmed")
                press("standard", "standard view", 270, 1000)
                expect("returned", "beacon name north apply text")
                workbench("revoke", "example.novelist.workbench")
                expect("revoked", "player stopped")
                assert story.read_bytes() == source and not (project / "novel.json").exists()
                print("PASS explicit text, refused input, retry, Backspace, Enter, revocation",
                      "live=" + str(live), fingerprint(binary))
                return
            if wheel:
                def wheel_text(name):
                    path = shot(name)
                    return " ".join(norm(r["text"]) for r in words(path)
                                    if 270 <= int(r["left"]) < 1000), path

                def wheel_button(path, click=False):
                    # Find the pale button against the dark page before reading its
                    # label. A one-pixel scroll difference can foil full-page OCR.
                    pixels = sp.check_output(["convert", path, "-crop", "190x315+400+517",
                                              "+repage", "-depth", "8", "gray:-"])
                    rows = [i for i in range(315)
                            if sum(v > 180 for v in pixels[190*i:190*(i+1)]) > 90]
                    if not rows:
                        return False
                    top, end = rows[0], rows[-1] + 1
                    strip = f"P5\n190 {end-top}\n255\n".encode() + pixels[190*top:190*end]
                    label = sp.check_output(["tesseract", "stdin", "stdout", "--psm", "7"],
                                            input=strip, stderr=sp.DEVNULL).decode()
                    if "wheel beacon" not in label.lower():
                        return False
                    if click:
                        x, y = 495, 517 + (top + end) // 2
                        XT.XTestFakeMotionEvent(d, -1, x, y, 0)
                        X.XFlush(d)
                        time.sleep(2)
                        ui.click(x, y)
                    return True

                def turn(button):
                    # Physical X11 wheel events over the scaled story image.
                    XT.XTestFakeMotionEvent(d, -1, 620, 600, 0)
                    X.XFlush(d)
                    for _ in range(10):
                        XT.XTestFakeButtonEvent(d, button, 1, 0)
                        XT.XTestFakeButtonEvent(d, button, 0, 0)
                        X.XFlush(d)
                        time.sleep(.12)
                    time.sleep(1.5)

                top, path = wheel_text("wheel-top")
                assert "wheel top marker" in top and "wheel complete" not in top, path
                # The dock's controls must stay visible while the story scrolls.
                turn(5)
                bottom, path = wheel_text("wheel-bottom")
                assert wheel_button(path) and "wheel top marker" not in bottom, path
                assert "interact directly" not in bottom and "standard view" in bottom, path
                assert ("sampling visible changes" in bottom) == live, path
                turn(4)
                restored, path = wheel_text("wheel-restored")
                assert "wheel top marker" in restored and "wheel beacon" not in restored, path
                turn(5)
                _, path = wheel_text("wheel-click")
                assert wheel_button(path, click=True), path
                deadline = time.monotonic() + 12
                while time.monotonic() < deadline:
                    time.sleep(.5)
                    complete, path = wheel_text("wheel-complete")
                    if "wheel complete" in complete:
                        break
                else:
                    raise AssertionError(f"Scrolled control did not activate: {path}")
                workbench("revoke", "example.novelist.workbench")
                deadline = time.monotonic() + 15
                while time.monotonic() < deadline:
                    time.sleep(1)
                    stopped, path = wheel_text("wheel-revoked")
                    if "player stopped" in stopped or "grant" in stopped or "publishing" in stopped:
                        break
                else:
                    raise AssertionError(f"Player did not visibly stop after revocation: {path}")
                assert story.read_bytes() == source
                assert not (project / "novel.json").exists()
                print("PASS direct wheel scrolling, restoration, activation", fingerprint(binary))
                return
            if hold:
                def story_text(path):
                    return " ".join(norm(r["text"]) for r in words(path)
                                    if 270 <= int(r["left"]) < 1000)

                ready = shot("hold-ready")
                assert "beacon ready" in story_text(ready), ready
                # The native HTML button is small enough for full-window OCR
                # to omit it. Verify the calibrated crop before pressing.
                crop = sp.check_output(["convert", ready, "-crop", "140x40+400+592",
                                        "+repage", "-resize", "400%", "png:-"])
                label = sp.check_output(["tesseract", "stdin", "stdout", "--psm", "6"],
                                        input=crop, stderr=sp.DEVNULL).decode()
                assert "hold beacon" in label.lower(), (label, ready)
                x, y = 460, 611
                if timing:
                    import ctypes
                    X.XSync.argtypes = [ctypes.c_void_p, ctypes.c_int]
                    X.XSync.restype = ctypes.c_int
                    samples = []
                    last_sequence = 0

                    def sync_stamp():
                        X.XSync(d, 0)
                        return time.monotonic_ns()

                    for duration in (70, 300, 1200):
                        for repeat in range(3):
                            XT.XTestFakeMotionEvent(d, -1, x, y, 0)
                            sync_stamp()
                            time.sleep(.5)
                            XT.XTestFakeButtonEvent(d, 1, 1, 0)
                            down = sync_stamp()
                            try:
                                time.sleep(duration / 2000)
                                XT.XTestFakeMotionEvent(d, -1, x + 40, y, 0)
                                move = sync_stamp()
                                time.sleep(duration / 2000)
                            finally:
                                XT.XTestFakeButtonEvent(d, 1, 0, 0)
                                up = sync_stamp()
                            sample = dict(requested_ms=duration, repeat=repeat + 1,
                                          x_sync_ns=[down, move, up],
                                          x_interval_ms=[(move-down)/1e6, (up-move)/1e6])
                            # Read only the rendered story after release. No extra
                            # browser captures or input are issued by this probe.
                            deadline = time.monotonic() + 10
                            text = ""
                            match = None
                            attempts = 0
                            while attempts < 3 and time.monotonic() < deadline:
                                attempts += 1
                                time.sleep(.5)
                                frame = shot(f"timing-{duration}-{repeat+1}")
                                values, text, ocr_method = read_timing(frame)
                                if values and values[0] > last_sequence:
                                    match = values
                                    break
                                match = None
                            if match:
                                values = match
                                seq, count = values[:2]
                                last_sequence = seq
                                events = [values[2:5], values[5:8], values[8:11]]
                                expected_sequence = len(samples) + 1
                                intervals = [events[1][0]-events[0][0],
                                             events[2][0]-events[1][0]]
                                sample.update(browser_sequence=seq, expected_sequence=expected_sequence,
                                              pressed_moves=count,
                                              browser_events_ms_x=events,
                                              order_valid=bool(seq == expected_sequence and count == 1
                                                  and events[1][0] and
                                                  events[0][0] <= events[1][0] <= events[2][0] and
                                                  abs((events[1][2]-events[0][2])-40) <= 2 and
                                                  abs(events[2][2]-events[1][2]) <= 2),
                                              browser_interval_ms=intervals,
                                              midpoint_drift_ms=intervals[0]-sample["x_interval_ms"][0],
                                              total_drift_ms=sum(intervals)-sum(sample["x_interval_ms"]))
                            else:
                                sample["ocr_unreadable"] = True
                            sample["ocr_attempts"] = attempts
                            sample["ocr_method"] = ocr_method
                            (output / f"timing-{duration}-{repeat+1}.txt").write_text(text)
                            samples.append(sample)
                    aggregate = {}
                    for duration in (70, 300, 1200):
                        group = [s for s in samples if s["requested_ms"] == duration]
                        valid = [s for s in group if s.get("order_valid")]
                        aggregate[str(duration)] = dict(
                            trials=len(group), verified_order=len(valid),
                            unreadable=sum(bool(s.get("ocr_unreadable")) for s in group),
                            x_total_ms=[round(sum(s["x_interval_ms"]), 2) for s in group],
                            browser_total_ms=[sum(s["browser_interval_ms"]) for s in valid])
                        if valid:
                            aggregate[str(duration)]["browser_median_ms"] = statistics.median(
                                sum(s["browser_interval_ms"]) for s in valid)
                            for key in ("midpoint_drift_ms", "total_drift_ms"):
                                values = [s[key] for s in valid]
                                aggregate[str(duration)][key] = dict(
                                    samples=values, median=statistics.median(values))
                        aggregate[str(duration)]["x_median_ms"] = statistics.median(
                            sum(s["x_interval_ms"]) for s in group)
                    (output / "timing.json").write_text(json.dumps(
                        dict(samples=samples, aggregate=aggregate, playback="continuous" if continuous else "live",
                             clock="Browser event.timeStamp and performance.now in ms; XSync monotonic_ns",
                             note="Rendered browser clocks, with OCR fallback; no real-time tolerance assumed"),
                        indent=2) + "\n")
                    assert len(samples) == 9 and all(s.get("order_valid") for s in samples), (
                        "Timing requires nine readable sequential down/move/up observations "
                        "with one 40px move each; see timing.json")
                if not timing:
                    XT.XTestFakeMotionEvent(d, -1, x, y, 0)
                    X.XFlush(d)
                    time.sleep(.5)
                    XT.XTestFakeButtonEvent(d, 1, 1, 0)
                    X.XFlush(d)
                    if drag:
                        # Deliver actual motion while button 1 is down, then release
                        # promptly. The script requires a pointermove with buttons=1.
                        try:
                            time.sleep(.035)
                            XT.XTestFakeMotionEvent(d, -1, x + 40, y, 0)
                            X.XFlush(d)
                            time.sleep(.035)
                        finally:
                            XT.XTestFakeButtonEvent(d, 1, 0, 0)
                            X.XFlush(d)
                        deadline = time.monotonic() + 12
                        while time.monotonic() < deadline:
                            time.sleep(.4)
                            dragged = shot("drag-released")
                            if "drag complete" in story_text(dragged):
                                break
                        else:
                            raise AssertionError(f"Pressed pointer motion was not observed: {dragged}")
                    else:
                        try:
                            deadline = time.monotonic() + 12
                            while time.monotonic() < deadline:
                                time.sleep(.4)
                                held = shot("hold-pressed")
                                text = story_text(held)
                                if "beacon held" in text:
                                    assert "beacon complete" not in text, text
                                    break
                            else:
                                raise AssertionError(f"Held state was not visible before release: {held}")
                            if cancel:
                                ui.key("Escape")
                                deadline = time.monotonic() + 12
                                while time.monotonic() < deadline:
                                    time.sleep(.4)
                                    cancelled = shot("hold-cancelled")
                                    text = story_text(cancelled)
                                    if "play from beginning" in text and "standard view" not in text:
                                        break
                                else:
                                    raise AssertionError(f"Player did not close on held Escape: {cancelled}")
                        finally:
                            XT.XTestFakeButtonEvent(d, 1, 0, 0)
                            X.XFlush(d)
                    if drag:
                        pass
                    elif cancel:
                        press("reopen-play", "play from beginning")
                        press("reopen-direct", "interact directly")
                        press("reopen-live", "live view", 270, 1000)
                    else:
                        deadline = time.monotonic() + 12
                        while time.monotonic() < deadline:
                            time.sleep(.4)
                            released = shot("hold-released")
                            if "beacon complete" in story_text(released):
                                break
                        else:
                            raise AssertionError(f"Release did not complete the hold: {released}")
            press("quay", "take the lantern", 270, 1000)
            clicked = time.monotonic()
            # Wait for the click response, without sending any further input.
            deadline = clicked + 8
            while time.monotonic() < deadline:
                immediate = shot("after-click")
                immediate_text = " ".join(norm(r["text"]) for r in words(immediate) if 270 <= int(r["left"]) < 1000)
                if "read the sign" in immediate_text and "signals 0" in immediate_text:
                    break
                time.sleep(.25)
            else:
                raise AssertionError(f"Did not reach Signal Gate: {immediate}")
            if hold or continuous:
                pass
            elif reveal:
                assert "the last ferry is called bracken" not in immediate_text, immediate_text
                press("read-sign", "read the sign", 270, 1000, settle=True)
                deadline = time.monotonic() + 15
                while time.monotonic() < deadline:
                    time.sleep(.5)
                    path = shot("revealed-sign")
                    text = " ".join(norm(r["text"]) for r in words(path) if 270 <= int(r["left"]) < 1000)
                    if "the last ferry is called bracken" in text:
                        break
                else:
                    raise AssertionError(f"Native link failed with live={live}: {path}")
            else:
                assert "live beacon arrived" not in immediate_text, immediate_text
                deadline = clicked + 25
                while time.monotonic() < deadline:
                    time.sleep(1)
                    path = shot("live-sample")
                    text = " ".join(norm(r["text"]) for r in words(path) if 270 <= int(r["left"]) < 1000)
                    if "live beacon arrived" in text:
                        break
                else:
                    raise AssertionError(f"Delayed marker not observed without input: {path}")
            press("after-delay", "signal again", 270, 1000)
            time.sleep(1.5)
            status = shot("after-signal")
            text = " ".join(norm(r["text"]) for r in words(status) if 270 <= int(r["left"]) < 1000)
            assert "signals 1" in text, text
            workbench("revoke", "example.novelist.workbench")
            deadline = time.monotonic() + 15
            while time.monotonic() < deadline:
                time.sleep(1)
                path = shot("revoked")
                text = " ".join(norm(r["text"]) for r in words(path))
                if "player stopped" in text or "grant" in text or "publishing" in text:
                    break
            else:
                raise AssertionError(f"Player did not visibly stop after revocation: {path}")
            assert story.read_bytes() == source
            assert not (project / "novel.json").exists()
        print("PASS", "continuous playback" if continuous else "live drag" if drag else "live hold" if hold else "native reveal" if reveal else "delayed reveal without input",
              f"live={live}", "subsequent story input, revocation", fingerprint(binary))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ("binary", "cli", "output"):
        parser.add_argument(name, type=Path)
    mode = parser.add_mutually_exclusive_group(required=True)
    mode.add_argument("--live", action="store_true")
    mode.add_argument("--no-live", action="store_true", help="Use on-demand direct view for wheel or keyboard checks")
    parser.add_argument("--keyboard", action="store_true", help="Check explicit input in a scrolled story field")
    parser.add_argument("--wheel", action="store_true", help="Check wheel routing in the direct story viewport")
    parser.add_argument("--reveal", action="store_true", help="Compare native link reveal with live view on and off")
    parser.add_argument("--hold", action="store_true", help="Verify a scripted hold and release in live view")
    parser.add_argument("--drag", action="store_true", help="Verify a brief held pointer motion and release")
    parser.add_argument("--timing", action="store_true", help="Measure browser and XSync pointer intervals")
    parser.add_argument("--continuous", action="store_true", help="Measure continuous animated sampling")
    parser.add_argument("--cancel", action="store_true", help="Cancel the held player with Escape and reopen")
    parser.add_argument("--sustained", action="store_true", help="Add three minutes of continuous playback")
    args = parser.parse_args()
    if args.sustained and (not args.continuous or args.hold):
        parser.error("--sustained requires --live --continuous without gestures")
    if args.hold and args.reveal:
        parser.error("--hold and --reveal are separate checks")
    if args.cancel and not args.hold:
        parser.error("--cancel requires --hold")
    if args.drag and (not args.hold or args.cancel):
        parser.error("--drag requires --hold and cannot be combined with --cancel")
    if args.timing and not (args.hold and args.drag):
        parser.error("--timing requires --hold --drag")
    if args.continuous and ((args.hold and not args.timing) or args.wheel or args.reveal or args.no_live):
        parser.error("--continuous is a separate live sampling check")
    if args.wheel and (args.hold or args.reveal):
        parser.error("--wheel cannot be combined with hold or reveal checks")
    if args.keyboard and (args.wheel or args.continuous or args.hold or args.reveal):
        parser.error("--keyboard runs separately")
    if args.no_live and not (args.wheel or args.keyboard):
        parser.error("--no-live requires --wheel or --keyboard")
    binary, cli, output = args.binary.resolve(strict=True), args.cli.resolve(strict=True), args.output.resolve()
    if args.reveal:
        failures = []
        for live in (True, False):
            try:
                check(binary, cli, output / ("live" if live else "on-demand"), reveal=True, live=live)
            except AssertionError as error:
                failures.append(str(error))
        if failures:
            raise SystemExit("\n".join(failures))
    else:
        check(binary, cli, output, live=not args.no_live, hold=args.hold, cancel=args.cancel, drag=args.drag, timing=args.timing, wheel=args.wheel, continuous=args.continuous, keyboard=args.keyboard, sustained=args.sustained)
