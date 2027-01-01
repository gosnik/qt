#!/usr/bin/python3
"""Check table navigation on a disposable Linux display and accessibility bus."""
import argparse
from contextlib import ExitStack
import json
import os
from pathlib import Path
import runpy
import subprocess as sp
import sys
import tempfile
import time

from qt_xvfb import Desktop, private_display, window, child, fingerprint

helpers = runpy.run_path(str(Path(__file__).with_name("check-editor-accessibility.py")))


def run(args):
    import gi
    gi.require_version("Atspi", "2.0")
    from gi.repository import Atspi, GLib

    Atspi.init()
    sp.run(["gdbus", "call", "--session", "--dest", "org.a11y.Bus",
            "--object-path", "/org/a11y/bus", "--method",
            "org.freedesktop.DBus.Properties.Set", "org.a11y.Status", "IsEnabled",
            "<true>"], check=True)
    desktop = Atspi.get_desktop(0)
    announcements = []

    def heard(event, *_):
        announcements.append(str(event.any_data))

    listener = Atspi.EventListener.new(heard, None)
    listener.register("object:announcement")

    def settle():
        limit = time.monotonic() + .4
        while time.monotonic() < limit:
            GLib.MainContext.default().iteration(False)
            time.sleep(.005)

    def editor(node):
        if (node.get_role_name() == "entry" and node.get_name() == "Draft.md"
                and node.get_state_set().contains(Atspi.StateType.FOCUSED)):
            return node
        for index in range(node.get_child_count()):
            found = editor(node.get_child_at_index(index))
            if found is not None:
                return found
        return None

    if args.mutter:
        from qt_mutter import private_mutter
        session = private_mutter(desktop)
    else:
        session = private_display(60)
    with tempfile.TemporaryDirectory() as tmp, session as (name, display), ExitStack() as stack:
        root = Path(tmp) / "project-first"
        root.mkdir()
        file = root / "Draft.md"
        raw = "| [Place](hidden-notes.md) | Weather |\r\n| --- | --- |\r\n| Pier | Calm |\r\n\r\nTail\r\n"
        if args.pipes:
            raw = "| [Place\\|Map](hidden-notes.md) | Weather |\r\n| --- | --- |\r\n| \\|Pier\\|West | Calm |\r\n\r\nTail\r\n"
        if args.formatting:
            raw = "Sea[^1] and mist.\r\n\r\n[^1]: Fog.\r\n\r\n" + raw
        file.write_bytes(raw.encode())
        env = dict(name, WGPU_FORCE_FALLBACK_ADAPTER="1") if args.mutter else dict(os.environ, DISPLAY=name)
        env.update(QT_CODING_AGENT_DIR=f"{tmp}/agent", WGPU_BACKEND="vulkan")
        if args.orca:
            log, reader = helpers["start_speech"](stack, Path(tmp), env, True)
        app = stack.enter_context(child([args.binary, "--cwd", root, "--no-extensions"], env=env))
        if args.mutter:
            display.attach(app)
            time.sleep(1.5)
            display.open_editor(file.name)
            time.sleep(1.0)
        else:
            ui = Desktop(display, window(name, app))
            time.sleep(1.5)
            ui.click(74, 216)
            time.sleep(.8)
            ui.click(320, 220)
        time.sleep(.5)

        def key(symbol, modifier=None):
            if args.mutter and symbol == "Tab":
                # Send physical keys. Requesting the unshifted Tab keysym
                # can override a held Shift on the virtual GNOME keyboard.
                display.check()
                for code in ([42, 15] if modifier else [15]):
                    display.call("NotifyKeyboardKeycode", "(ub)", code, True)
                    time.sleep(.1)
                for code in ([15, 42] if modifier else [15]):
                    display.call("NotifyKeyboardKeycode", "(ub)", code, False)
                    time.sleep(.1)
            else:
                helpers["key"](display, symbol, modifier)

        locations = []
        selections = []

        def check(expected, selected=""):
            settle()
            deadline = time.monotonic() + 3
            while True:
                frame = display.focused() if args.mutter else desktop
                entry = editor(frame) if frame is not None else None
                if entry is not None:
                    entry.clear_cache()
                    if (entry.get_description() or "") == expected:
                        break
                if time.monotonic() >= deadline:
                    raise AssertionError((expected, entry.get_description() if entry else "lost focus"))
                settle()
            text = Atspi.Text.get_text(entry, 0, entry.get_character_count())
            description = entry.get_description() or ""
            assert "hidden-notes.md" not in text + description + str(announcements)
            assert description == expected, (description, expected)
            if Atspi.Text.get_n_selections(entry):
                bounds = Atspi.Text.get_selection(entry, 0)
                actual = text[bounds.start_offset:bounds.end_offset]
            else:
                actual = ""
            assert actual == selected, (actual, selected)
            selections.append(actual)
            locations.append(description)
            return text

        key("Home", "Control_L")
        if args.formatting:
            for _ in "Sea[1":
                key("Right", "Shift_L")
            check("", "Sea[1")
            key("b", "Control_L")
            check("Include the whole footnote marker. Expand selection with Ctrl+Shift+Space", "Sea[1")
            if args.expand:
                def find_expand(node):
                    if (node.get_role_name() == "button"
                            and node.get_name().startswith("Expand selection")):
                        return node
                    for i in range(node.get_child_count()):
                        if found := find_expand(node.get_child_at_index(i)):
                            return found
                    return None

                button = find_expand(display.focused() if args.mutter else desktop)
                if button is None or not Atspi.Action.do_action(button, 0):
                    raise RuntimeError("Cannot activate Expand selection via AT-SPI")
                check("", "Sea[1]")
                key("s", "Control_L")
                settle()
            key("Home", "Control_L")
            check("")
            assert file.read_bytes() == raw.encode()
            for _ in range(4):
                key("Down")
        key("Down")
        key("Down")
        key("Right")
        key("Right")
        heading = "Place|Map" if args.pipes else "Place"
        first, second = f"Row 2, column 1, {heading}", "Row 2, column 2, Weather"
        check(first)
        key("Tab")
        check(second, "Calm")
        key("Tab", "Shift_L")
        check(first, "|Pier|West" if args.pipes else "Pier")
        key("Tab")
        check(second, "Calm")
        key("Tab")
        check(f"Row 3, column 1, {heading}")
        key("x")
        assert "x" in check(f"Row 3, column 1, {heading}")
        key("End", "Control_L")
        check("")
        key("s", "Control_L")
        settle()
        expected = raw.replace("| Calm |", "| Calm |\r\n| x |  |").encode()
        deadline = time.monotonic() + 5
        while file.read_bytes() != expected:
            if time.monotonic() >= deadline:
                raise AssertionError("Saved Markdown differed from expected table")
            time.sleep(.1)
        result = dict(build=fingerprint(args.binary), locations=locations, selections=selections)
        assert not [line for line in announcements if line.startswith("Row ")], announcements
        if args.orca:
            reader.terminate()
            reader.wait(timeout=6)
            transcript = log.read_text(errors="replace")
            assert "hidden-notes.md" not in transcript
            for name, marker in (("orca", "SPEECH OUTPUT: '"), ("dispatcher", "SPEECH DISPATCHER: Speaking '")):
                spoken = [line.partition(marker)[2].partition("'")[0] for line in transcript.splitlines()
                          if marker + "Row " in line]
                expected_rows = [location for location in locations if location.startswith("Row ")][:5]
                assert spoken == expected_rows, (name, spoken, expected_rows)
                if args.formatting:
                    guidance = [line.partition(marker)[2].partition("'")[0]
                                for line in transcript.splitlines()
                                if marker in line and "Include the whole footnote marker" in line]
                    assert len(guidance) == 1, (name, guidance)
                    result[name + "_guidance"] = guidance
                result[name] = spoken
            result["nonzero_pcm_bytes"] = sum(b != 0 for b in (Path(tmp) / "voice.raw").read_bytes())
            assert result["nonzero_pcm_bytes"] > 0
        args.output.parent.mkdir(parents=True, exist_ok=True)
        args.output.write_text(json.dumps(result, indent=2)+"\n")
        print("PASS table context, focus, hidden destination, navigation, typing and save")


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("binary", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--expand", action="store_true", help="Activate the formatting suggestion using AT-SPI")
    parser.add_argument("--formatting", action="store_true", help="Check a refused emphasis command and stale guidance before table navigation")
    parser.add_argument("--orca", action="store_true")
    parser.add_argument("--mutter", action="store_true", help="Use a private GNOME Wayland seat")
    parser.add_argument("--pipes", action="store_true", help="Check escaped pipes in a linked header and body cell")
    options = parser.parse_args()
    if options.expand:
        options.formatting = True
    options.binary = options.binary.resolve(strict=True)
    if os.environ.get("QT_PRIVATE_TABLE_BUS") == "1":
        run(options)
    else:
        with tempfile.TemporaryDirectory() as home:
            env = dict(PATH="/usr/bin:/bin", HOME=home, XDG_RUNTIME_DIR=home,
                       GSETTINGS_BACKEND="memory", LANG="C.UTF-8", QT_PRIVATE_TABLE_BUS="1")
            if options.mutter:
                env.update(QT_PRIVATE_EDITOR_BUS="1", GIO_USE_VFS="local", PATH=os.environ["PATH"])
            sys.exit(sp.call(["dbus-run-session", "--", sys.executable, __file__, *sys.argv[1:]], env=env))
