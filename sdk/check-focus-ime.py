#!/usr/bin/python3
"""Private native Wayland composition in a formatted Focus passage."""
import argparse
from contextlib import ExitStack
import json
import os
from pathlib import Path
import subprocess as sp
import sys
import tempfile
import time

from qt_wayland import input_method, private_wayland
from qt_xvfb import child
from runpy import run_path

helpers = run_path(str(Path(__file__).with_name("check-editor-accessibility.py")))
key = helpers["key"]

RAW = "🌊 Before Café **tide 海** and [harbor](target) glow 🐚.\r\nSecond line.\r\n"
VISIBLE = "🌊 Before Café tide 海 and harbor glow 🐚.\nSecond line.\n"
PASSAGE = "tide 海"
PREFIX = "🌊 Before Café "
ANY_SELECTION = object()


def run(args):
    import gi
    gi.require_version("Atspi", "2.0")
    from gi.repository import Atspi
    Atspi.init()
    desktop = Atspi.get_desktop(0)

    def entries(node):
        if node.get_role_name() == "entry":
            yield node
        for i in range(node.get_child_count()):
            yield from entries(node.get_child_at_index(i))

    sp.run(["gdbus", "call", "--session", "--dest", "org.a11y.Bus",
            "--object-path", "/org/a11y/bus", "--method",
            "org.freedesktop.DBus.Properties.Set", "org.a11y.Status",
            "IsEnabled", "<true>"], check=True)

    out = args.output.resolve()
    out.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory() as tmp, private_wayland() as (name, display), ExitStack() as stack:
        root = Path(tmp) / "project-first"
        root.mkdir()
        file = root / "article.md"
        file.write_bytes(RAW.encode())
        env = dict(name, QT_CODING_AGENT_DIR=tmp + "/agent", WGPU_BACKEND="vulkan",
                   WGPU_FORCE_FALLBACK_ADAPTER="1")
        compose = stack.enter_context(input_method(env, args.xml, Path(tmp)))
        app = stack.enter_context(child([args.binary, "--cwd", root, "--no-extensions"], env=env))
        display.attach(app)
        time.sleep(1.5)

        def verify(text, caret=None, selection=None):
            deadline = time.monotonic() + 8
            last = []
            while time.monotonic() < deadline:
                display.check()
                time.sleep(.15)
                last = []
                for node in entries(desktop):
                    if node.get_name() != file.name or not node.get_state_set().contains(Atspi.StateType.FOCUSED):
                        continue
                    size = node.get_character_count()
                    value = Atspi.Text.get_text(node, 0, size)
                    span = None
                    if Atspi.Text.get_n_selections(node):
                        bounds = Atspi.Text.get_selection(node, 0)
                        span = (bounds.start_offset, bounds.end_offset)
                    position = Atspi.Text.get_caret_offset(node)
                    last.append((size, value == text, position, span))
                    if (value == text and (caret is None or position == caret)
                            and (selection is ANY_SELECTION or span == selection)):
                        return node
            raise RuntimeError(f"Accessibility mismatch: length={len(text)}, caret={caret}, "
                               f"selection={selection}, observed={last}")

        def shot(label):
            display.check()
            sp.run(["grim", str(out / (label + ".png"))], env=env, check=True)

        def candidate_sample(region):
            display.check()
            return sp.check_output(["grim", "-g", region, "-t", "ppm", "-"], env=env)

        def await_candidate(region, baseline, visible):
            deadline = time.monotonic() + 4
            while time.monotonic() < deadline:
                sample = candidate_sample(region)
                assert len(sample) == len(baseline)
                changed = sum(a != b for a, b in zip(sample, baseline))
                # The sample lies below the text, but tolerate a blinking caret
                # or small compositor damage at its edge.
                if (visible and changed > 300) or (not visible and changed < 100):
                    return changed
                time.sleep(.1)
            raise RuntimeError(f"Candidate visibility {visible} did not settle (changed={changed})")

        def press(symbol, mod=None):
            key(display, symbol, mod)
            time.sleep(.15)

        def palette(query):
            press("k", "Control_L")
            for char in query:
                press(char)
            press("Return")
            time.sleep(.8)

        def save(expected):
            press("s", "Control_L")
            deadline = time.monotonic() + 6
            while time.monotonic() < deadline:
                if file.read_bytes() == expected.encode():
                    return
                time.sleep(.1)
            raise RuntimeError("Saved Markdown differs from expected source")

        palette("article")
        palette("compose")
        # Click the central writing surface to focus its formatted editor.
        display.click(410, 209)
        press("Home", "Control_L")
        verify(VISIBLE, 0)
        for _ in PREFIX:
            press("Right")
        for _ in PASSAGE:
            press("Right", "Shift_L")
        start = len(PREFIX)
        verify(VISIBLE, start + len(PASSAGE), (start, start + len(PASSAGE)))
        shot("compose-selection")
        press("F10")
        time.sleep(.7)
        verify(PASSAGE)
        press("a", "Control_L")
        verify(PASSAGE, len(PASSAGE), (0, len(PASSAGE)))
        shot("focus-selection")
        editor = verify(PASSAGE, len(PASSAGE), (0, len(PASSAGE)))
        cell = Atspi.Text.get_character_extents(editor, len(PASSAGE) - 1, Atspi.CoordType.SCREEN)
        if cell.x < 0 or cell.y < 0 or cell.width <= 0 or cell.height <= 0:
            raise RuntimeError(f"Missing focused passage character bounds: {cell}")
        region = f"{cell.x + cell.width},{cell.y + cell.height + 2} 140x21"
        baseline = candidate_sample(region)
        compose(b"p")
        preedit_changed = await_candidate(region, baseline, True)
        verify(PASSAGE, len(PASSAGE), (0, len(PASSAGE)))
        assert file.read_bytes() == RAW.encode()
        shot("preedit")
        compose(b"x")
        cancelled_changed = await_candidate(region, baseline, False)
        verify(PASSAGE, len(PASSAGE), (0, len(PASSAGE)))
        assert file.read_bytes() == RAW.encode()
        shot("cancelled")
        compose(b"p")
        time.sleep(.3)
        compose(b"c")
        edited = RAW.replace("tide 海", "日本", 1)
        verify("日本", 2)
        assert file.read_bytes() == RAW.encode()
        save(edited)
        shot("committed")
        press("z", "Control_L")
        undone = verify(PASSAGE, selection=ANY_SELECTION)
        undo_caret = Atspi.Text.get_caret_offset(undone)
        undo_range = None
        if Atspi.Text.get_n_selections(undone):
            bounds = Atspi.Text.get_selection(undone, 0)
            undo_range = (bounds.start_offset, bounds.end_offset)
        assert undo_caret == len(PASSAGE) and undo_range == (0, len(PASSAGE))
        save(RAW)
        shot("undone")
        # The same focused selection now spans a paragraph boundary.
        compose(b"p")
        time.sleep(.3)
        verify(PASSAGE, len(PASSAGE), (0, len(PASSAGE)))
        assert file.read_bytes() == RAW.encode()
        compose(b"m")
        paragraphs = "海\n\n霧"
        verify(paragraphs, len(paragraphs))
        paragraph_source = RAW.replace("**tide 海**", "**海**\r\n\r\n**霧**", 1)
        save(paragraph_source)
        shot("paragraphs")
        press("z", "Control_L")
        verify(PASSAGE, len(PASSAGE), (0, len(PASSAGE)))
        save(RAW)
        press("Escape")
        time.sleep(.8)
        # Escape must leave the bounded passage without a second navigation.
        verify(VISIBLE, start + len(PASSAGE), (start, start + len(PASSAGE)))
        assert file.read_bytes() == RAW.encode()
        shot("compose-restored")
        (out / "result.json").write_text(json.dumps({
            "selection": [0, len(PASSAGE)], "source_unchanged_during_preedit": True,
            "paragraph_commit": paragraphs, "paragraph_caret": len(paragraphs),
            "paragraph_source": paragraph_source, "paragraph_undo": True,
            "commit": "single", "saved_source_exact": True, "undo_restored": True,
            "returned_to_compose": True, "transport": "private Wayland input-method-v2",
            "candidate_region": region, "preedit_changed_bytes": preedit_changed,
            "cancelled_changed_bytes": cancelled_changed, "undo_caret": undo_caret,
            "undo_selection": undo_range,
        }, indent=2) + "\n")
        print("PASS native Wayland Focus preedit, cancellation, commit, save, undo and Compose return")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("xml", type=Path)
    parser.add_argument("output", type=Path)
    args = parser.parse_args()
    args.binary = args.binary.resolve(strict=True)
    args.xml = args.xml.resolve(strict=True)
    if os.environ.get("QT_PRIVATE_FOCUS_IME") == "1":
        run(args)
    else:
        with tempfile.TemporaryDirectory() as home:
            env = dict(PATH=os.environ["PATH"], HOME=home, XDG_RUNTIME_DIR=home,
                       GSETTINGS_BACKEND="memory", LANG="C.UTF-8", QT_PRIVATE_FOCUS_IME="1")
            sys.exit(sp.call(["dbus-run-session", "--", sys.executable, __file__,
                              str(args.binary), str(args.xml), str(args.output.resolve())], env=env))
