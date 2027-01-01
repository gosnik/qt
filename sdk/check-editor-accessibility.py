#!/usr/bin/python3
"""Exercise QT's Linux editor on a private Linux display and accessibility bus."""

import argparse
import json
from contextlib import ExitStack
import mmap
import os
import re
from pathlib import Path
import subprocess as sp
import sys
import tempfile
import time

from qt_wayland import Wayland, input_method, private_wayland
from qt_xvfb import Desktop, X, XT, child, private_display, window


def key(display, symbol, modifier=None):
    if hasattr(display, "key"):
        return display.key(symbol, modifier)
    if isinstance(display, Wayland):
        display.check()
        display = display.xdisplay.d
    # Separate modifier transitions so winit receives them before the key.
    def send(name, down):
        code = X.XKeysymToKeycode(display, X.XStringToKeysym(name.encode()))
        XT.XTestFakeKeyEvent(display, code, down, 0)
        X.XFlush(display)
        time.sleep(0.08)

    modifiers = (modifier,) if isinstance(modifier, str) else modifier or ()
    for name in modifiers:
        send(name, 1)
    send(symbol, 1)
    send(symbol, 0)
    for name in reversed(modifiers):
        send(name, 0)


def start_speech(stack, home, env, capture):
    """A private Speech Dispatcher instance with no connection to host audio."""
    config = home / "spd"
    (config / "modules").mkdir(parents=True)
    (home / "log").mkdir()
    socket = home / "speech.sock"
    alsa = home / "null.conf"
    alsa.write_text("pcm.!default { type null }\npcm.null { type null }\n")
    device = "null"
    if capture:
        # ALSA writes only into this test's temporary directory. Speech
        # Dispatcher cannot reach a physical device via this configuration.
        device = "capture"
        alsa.write_text(alsa.read_text() + f'pcm.capture {{ type file slave.pcm "null" file "{home}/voice.raw" format "raw" }}\n')
    voice = Path("/etc/speech-dispatcher/modules/espeak-ng.conf")
    (config / "modules" / voice.name).write_bytes(voice.read_bytes())
    (config / "speechd.conf").write_text(
        f'AudioOutputMethod "alsa"\nAudioALSADevice "{device}"\n'
        'AddModule "espeak-ng" "sd_espeak-ng" "espeak-ng.conf"\nDefaultModule espeak-ng\n'
    )
    settings = dict(env, ALSA_CONFIG_PATH=str(alsa), PULSE_SERVER=f"unix:{home}/nopulse",
                    PIPEWIRE_REMOTE="qt-test-none", SPEECHD_ADDRESS=f"unix_socket:{socket}")
    dispatcher = stack.enter_context(child([
        "speech-dispatcher", "-s", "-t", "0", "-S", socket,
        "-P", home / "speech.pid", "-L", home / "log", "-C", config,
    ], env=settings))
    for _ in range(50):
        if socket.is_socket() and dispatcher.poll() is None:
            break
        time.sleep(0.1)
    else:
        raise RuntimeError("Private speech dispatcher unavailable")
    log = home / "speech.log"
    reader = stack.enter_context(child([
        "orca", "--speech-system", "speechdispatcherfactory",
        "--debug", "--debug-file", log,
    ], env=settings))
    for _ in range(80):
        if reader.poll() is not None:
            raise RuntimeError("Orca exited")
        if log.exists():
            # The debug file opens before Orca registers its listeners.
            time.sleep(1)
            return log, reader
        time.sleep(0.1)
    raise RuntimeError("Orca did not open its log")


def check_reader_events(transcript, text, offsets, initial_end=False, filename="Harbour.md"):
    """Attribute each announcement to the Harbour caret event that preceded it."""
    events = list(re.finditer(
        rf"EVENT MANAGER: object:text-caret-moved for \[entry: '{re.escape(filename)}'.*?\((\d+), 0, 0\)$",
        transcript, re.MULTILINE,
    ))
    observed = re.findall(
        rf"AXText: .*{re.escape(filename)}.*reports caret offset of (-?\d+)\.", transcript,
    )
    print(f"Reader caret samples {len(observed)}, first {observed[:4]}, "
          f"missing {observed.count('-1')}", flush=True)
    # The fresh editor may initially focus the end of the draft before
    # Ctrl+Home. Exclude only that startup offset and its announcements.
    if initial_end:
        # Page opens at the start. The settled formatted gate explicitly
        # navigates to End before Home, so discard startup events through
        # that independently verified end position.
        ends = [i for i, event in enumerate(events) if int(event[1]) == len(text)]
        if not ends:
            raise RuntimeError("Orca did not observe the explicit initial End")
        events = events[ends[-1] + 1:]
    elif events and int(events[0][1]) == len(text):
        events.pop(0)
    actual = [int(event[1]) for event in events]
    if actual != offsets:
        raise RuntimeError(f"Orca saw caret moves {actual}, expected {offsets}")
    boundaries = [*(event.start() for event in events), len(transcript)]
    lines = set(text.splitlines())

    def announcements(segment, channel):
        prefix = " - " + channel + "'"
        return [entry.partition(prefix)[2] for entry in segment.splitlines()
                if prefix in entry and entry.partition(prefix)[2] in lines]

    for step, offset in enumerate(offsets):
        segment = transcript[boundaries[step]:boundaries[step + 1]]
        expected = text[offset:].splitlines()[0]
        reasons = re.findall(r"TextEventReason\.([A-Z_]+)", segment)
        # A freshly focused entry may already be at zero. Orca explicitly
        # suppresses Ctrl+Home in that case. Require both announcements
        # inside this focus event and an independently logged zero offset.
        origin = "caret"
        if step == 0 and "DEFAULT: Event is for last saved cursor position" in segment:
            # Focus processing can finish after the caret event is queued.
            # Inspect through suppression, before the next caret event.
            suppression = transcript.index("DEFAULT: Event is for last saved cursor position", boundaries[0], boundaries[1])
            before_home = transcript[:suppression]
            focuses = list(re.finditer(
                rf"EVENT MANAGER: object:state-changed:focused for \[entry: '{re.escape(filename)}'.*\(1, 0, 0\)$",
                before_home, re.MULTILINE,
            ))
            focus = before_home[focuses[-1].start():] if focuses else ""
            if not re.search(rf"Setting last cursor position to .*{re.escape(filename)}.*\] +0$", focus, re.M):
                raise RuntimeError("Orca suppressed Home without a confirmed focus at zero")
            segment = focus
            origin = "focus, duplicate Home suppressed"
        for channel in ("SPEECH OUTPUT: ", "SPEECH DISPATCHER: Speaking "):
            spoken = announcements(segment, channel)
            if not spoken or any(sentence != expected for sentence in spoken):
                raise RuntimeError(
                    f"Step {step}, caret {offset}, {origin}, reasons {reasons}, "
                    f"{channel}expected {expected!r}, heard {spoken!r}"
                )
        print(f"Caret {offset}, {origin}, Orca and Dispatcher matched {expected!r}, reasons {reasons}")


def reader_event_summary(transcript, text, offsets, pcm, filename="Harbour.md"):
    """Retain observed event order without the raw debug log or audio."""
    lines = {line: n for n, line in enumerate(text.splitlines(), start=1)}
    events = []
    for entry in transcript.splitlines():
        if filename in entry:
            if re.search(rf"EVENT MANAGER: object:state-changed:focused for \[entry: '{re.escape(filename)}'.*\(1, 0, 0\)$", entry):
                events.append(["focus"])
            for name, pattern in (
                ("caret", rf"EVENT MANAGER: object:text-caret-moved for \[entry: '{re.escape(filename)}'.*?\((-?\d+), 0, 0\)$"),
                ("sample", rf"AXText: .*{re.escape(filename)}.*reports caret offset of (-?\d+)\."),
                ("cursor", rf"Setting last cursor position to .*{re.escape(filename)}.*\] +(-?\d+)$"),
            ):
                match = re.search(pattern, entry)
                if match:
                    events.append([name, int(match[1])])
        if "DEFAULT: Event is for last saved cursor position" in entry:
            events.append(["suppressed"])
        for name, channel in (("orca", "SPEECH OUTPUT: "), ("dispatcher", "SPEECH DISPATCHER: Speaking ")):
            _, found, spoken = entry.partition(" - " + channel + "'")
            if found and spoken in lines:
                events.append([name, lines[spoken]])
    return {"events": events, "expected_offsets": offsets, "pcm_nonzero_bytes": pcm}


def run(args):
    import gi
    gi.require_version("Atspi", "2.0")
    from gi.repository import Atspi

    Atspi.init()
    desktop = Atspi.get_desktop(0)
    def accessibility(enabled):
        sp.run([
            "gdbus", "call", "--session", "--dest", "org.a11y.Bus",
            "--object-path", "/org/a11y/bus", "--method",
            "org.freedesktop.DBus.Properties.Set", "org.a11y.Status", "IsEnabled",
            "<true>" if enabled else "<false>",
        ], check=True)

    accessibility(not args.late_access)

    def entries(node, role="entry"):
        if node.get_role_name() == role:
            yield node
        for i in range(node.get_child_count()):
            yield from entries(node.get_child_at_index(i), role)

    if args.mutter:
        from qt_mutter import private_mutter
        session = private_mutter(desktop)
    else:
        session = private_wayland() if args.wayland else private_display(60)
    with tempfile.TemporaryDirectory() as tmp, session as (name, display):
        root = Path(tmp) / "project-first"
        root.mkdir()
        # Opening Markdown selects Page before the virtual source layouter.
        file = root / ("Harbour.rs" if args.viewport else "Harbour.md")
        text = "Aé 日 🌊 שלום مرحبا end\nThe pier is quiet.\n" + "".join(
            f"{i:03} harbour\n" for i in range(40)
        )
        if args.wrapped:
            text = "".join(f"Station {i} — The café lights crossed the valley. " for i in range(500))
        if args.chunk:
            # Keep the first visual line narrow while crossing egui's 255-scalar split.
            text = "\u200b" * 252 + " " + text[text.index("שלום"):]
            assert text.index("שלום") == 253
        if args.ime_link:
            text = text.replace("مرحبا end", "مرحبا *end*")
        if args.hard_breaks:
            text = "海 café\nBlue mist\nCalm water.\n"

        if args.word_edges:
            text = "海 mist now\n\nA 海 mist.\n"
        is_task = args.nested_checklist or args.checklist or args.numbered_checklist
        if args.make_checklist:
            text = "Sea café\n\nTail.\n"
        elif args.numbered_checklist:
            text = "09) ☑ Sea café\n\nTail.\n"
        elif args.nested_checklist:
            text = "• Parent\n  ☑ Sea café\n  • Note\n\nTail.\n"
        elif args.checklist:
            text = "☑ Sea café\n\nTail.\n"

        def disk_bytes(visible):
            if args.make_checklist:
                marker = {"☐": "- [ ] ", "☑": "- [x] ", "•": "- ", "S": ""}[visible[0]]
                return (marker + '**Sea** [café](map.md "潮")\r\n\r\nTail.\r\n').encode()
            if is_task:
                state = {"☑": "X", "☐": " "}[visible[text.index("☑")]]
                marker = "09)" if args.numbered_checklist else "+"
                task = f'{marker} [{state}] **Sea** [café](map.md "潮")'
                if args.nested_checklist:
                    task = f"- Parent\r\n  {task}\r\n  + Note"
                return (task + "\r\n\r\nTail.\r\n").encode()
            if args.hard_breaks:
                return (visible.replace("Blue mist", "**Blue mist**")
                        .replace("café\n", "café\\\n")
                        .replace("mist**\n", "mist**  \n")
                        .replace("\n", "\r\n").encode())
            if args.formatted:
                # Same visible characters as the original gate. The source
                # delimiters must not become accessible text or shift offsets.
                before = visible
                if args.wrapped:
                    visible = visible.replace("Station 0", "**Station 0**", 1)
                else:
                    visible = visible.replace("The pier is quiet.", "The **pier** is quiet.", 1)
                    visible = visible.replace("000 harbour", "## 000 harbour", 1)
                assert visible != before
            if args.ime_link:
                label, remainder = visible.split(" שלום", 1)
                visible = f'[**{label}**](<archive/sea page.md> "海") שלום{remainder}'
                visible = visible.replace("*end*", r"\*end\*", 1).replace("\n", "\r\n")
            return visible.encode()

        file.write_bytes(disk_bytes(text))
        env = dict(name) if args.wayland else dict(os.environ, DISPLAY=name)
        env.update(QT_CODING_AGENT_DIR=tmp + "/agent", WGPU_BACKEND="vulkan")
        if args.wayland:
            env["WGPU_FORCE_FALLBACK_ADAPTER"] = "1"
        if args.viewport:
            env.update(QT_EDITOR_VIEWPORT="1", QT_EDITOR_VIEWPORT_TRACE="1")

        def verify(expected, caret, selection=None):
            deadline = time.monotonic() + 5
            last = None
            while time.monotonic() < deadline:
                time.sleep(0.15)
                # Avoid walking every Shell menu before each focused text query.
                tree = display.focused() if args.mutter else desktop
                if tree is None:
                    continue
                for node in entries(tree):
                    if node.get_name() != file.name or not node.get_state_set().contains(
                        Atspi.StateType.FOCUSED
                    ):
                        continue
                    size = node.get_character_count()
                    value = Atspi.Text.get_text(node, 0, size)
                    span = None
                    if Atspi.Text.get_n_selections(node):
                        bounds = Atspi.Text.get_selection(node, 0)
                        span = bounds.start_offset, bounds.end_offset
                    last = size, value == expected, Atspi.Text.get_caret_offset(node), span
                    if last == (len(expected), True, caret, selection):
                        return node
            raise RuntimeError(f"Expected {len(expected)} characters, caret {caret}, "
                               f"selection {selection}. Last observation {last}")

        def save(expected):
            key(display, "s", "Control_L")
            for _ in range(40):
                time.sleep(0.1)
                if file.read_bytes() == disk_bytes(expected):
                    return
            raise RuntimeError("Saved bytes differ from the selected edit")

        with ExitStack() as stack:
            if args.wayland_ime:
                compose = stack.enter_context(input_method(env, args.wayland_ime, Path(tmp)))
            if args.orca:
                speech_env = env.copy()
                if args.outer_orca:
                    # Observe the keyboard events Orca missed in native Sway
                    # at the outer private seat while QT stays Wayland-only.
                    speech_env.pop("WAYLAND_DISPLAY")
                    speech_env.update(DISPLAY=display.outer_display, XDG_SESSION_TYPE="x11")
                log, reader = start_speech(stack, Path(tmp), speech_env, args.speech_pcm)
            if args.ibus:
                env.update(XMODIFIERS="@im=ibus", GTK_IM_MODULE="ibus",
                           GIO_USE_VFS="local", IBUS_ADDRESS="unix:path=" + tmp + "/ibus.sock")
                daemon = stack.enter_context(child([
                    "ibus-daemon", "--xim", "--single", "--emoji-extension=disable",
                    "--address", env["IBUS_ADDRESS"],
                ], env=env))
                for _ in range(60):
                    if daemon.poll() is not None:
                        raise RuntimeError("Private IBus exited")
                    servers = sp.check_output(["xprop", "-root", "XIM_SERVERS"], env=env)
                    if b"@server=ibus" in servers:
                        break
                    time.sleep(0.1)
                else:
                    raise RuntimeError("Private XIM server unavailable")
                sp.run(["ibus", "engine", "table:cangjie5"], env=env, check=True)
            trace = Path(tmp) / "viewport.log"
            stderr = stack.enter_context(trace.open("wb")) if args.viewport else None
            app = stack.enter_context(child([args.binary, "--cwd", root, "--no-extensions"], env=env, stderr=stderr))
            if args.wayland:
                display.attach(app)
                ui = display
            else:
                ui = Desktop(display, window(name, app))
            time.sleep(1.5)
            if args.mutter:
                display.open_editor(file.name)
                if args.reader_events and not args.immediate_home:
                    # Establish the starting text and insertion point before
                    # testing navigation separately from focus acquisition.
                    if args.formatted:
                        verify(text, 0)
                        key(display, "End", "Control_L")
                    verify(text, len(text))
                    if args.formatted:
                        time.sleep(1)
            else:
                ui.click(74, 216)  # Navigator → the only fixture file
                time.sleep(0.8)
                ui.click(320, 300 if args.viewport else 220)
            key(display, "Home", "Control_L")
            if args.viewport:
                if b"qt editor viewport layout active" not in trace.read_bytes().splitlines():
                    raise RuntimeError("Requested viewport did not render the source fixture")
                print("Verified source viewport layout", flush=True)
            if args.late_access:
                time.sleep(0.5)
                if any(node.get_name() == file.name for node in entries(desktop)):
                    raise RuntimeError("Draft already published before activation")
                accessibility(True)
                # No keystroke or pointer movement should be needed to publish.
            editor = verify(text, 0)
            if args.make_checklist:
                def require_button(label):
                    frame = display.focused() if args.mutter else desktop
                    if not any(node.get_name() == label for role in ("button", "push button")
                               for node in entries(frame, role)):
                        raise RuntimeError(f"Missing accessible toolbar button {label}")

                if args.focus_passage:
                    key(display, "End", "Shift_L")
                    verify(text, 8, (0, 8))
                    key(display, "F10")
                    time.sleep(.7)
                    key(display, "Home", "Control_L")
                    text = "Sea café"
                    verify(text, 0)
                require_button("Checklist")
                mods = ("Control_L", "Alt_L")
                key(display, "u", mods)
                created = "☐ " + text
                verify(created, 2)
                require_button("Remove box")
                require_button("Mark done")
                save(created)
                key(display, "Return", mods)
                complete = "☑ " + text
                verify(complete, 2)
                require_button("Reopen task")
                save(complete)
                key(display, "u", mods)
                listed = "• " + text
                verify(listed, 2)
                save(listed)
                for draft, caret in [(complete, 2), (created, 2), (text, 0)]:
                    key(display, "z", "Control_L")
                    verify(draft, caret)
                    save(draft)
                print("Verified checklist labels, creation, completion, removal, caret, Save and three Undo steps")
                return
            if is_task:
                marker = text.index("☑")
                for _ in range(marker):
                    key(display, "Right")
                verify(text, marker)
                key(display, "Right", "Shift_L")
                verify(text, marker + 1, (marker, marker + 1))
                key(display, "Right")
                verify(text, marker + 1)
                key(display, "Return", ("Control_L", "Alt_L"))
                toggled = text.replace("☑", "☐", 1)
                verify(toggled, marker + 1)
                save(toggled)
                key(display, "z", "Control_L")
                verify(text, marker + 1)
                save(text)
                print("Verified checkbox text, selection, caret, toggle, CRLF and Undo")
                return
            if args.word_edges:
                for start, end in [(0, 1), (text.rindex("mist"), text.rindex("mist") + 4)]:
                    if start:
                        key(display, "End", "Control_L")
                        for _ in range(len(text) - end):
                            key(display, "Left")
                    for _ in range(end - start):
                        key(display, "Left" if start else "Right", "Shift_L")
                    verify(text, start if start else end, (start, end))
                    key(display, "Delete")
                    edited = text[:start] + text[end:]
                    verify(edited, start)
                    save(edited)
                    key(display, "z", "Control_L")
                    key(display, "Home", "Control_L")
                    verify(text, 0)
                    save(text)
                print("Verified accessible leading and trailing words, selections, caret, CRLF and Undo")
                return
            if args.hard_breaks:
                for at in [text.index("\n"), text.index("\n", text.index("\n") + 1)]:
                    key(display, "Home", "Control_L")
                    for _ in range(at):
                        key(display, "Right")
                    verify(text, at)
                    key(display, "Right", "Shift_L")
                    verify(text, at + 1, (at, at + 1))
                    key(display, "Delete")
                    edited = text[:at] + text[at + 1:]
                    verify(edited, at)
                    save(edited)
                    key(display, "z", "Control_L")
                    key(display, "Home", "Control_L")
                    verify(text, 0)
                    save(text)
                print("Verified two accessible hard breaks, joined Markdown and exact Undo")
                return
            if args.wrapped:
                key(display, "End", "Control_L")
                verify(text, len(text))
                key(display, "Left", "Shift_L")
                verify(text, len(text) - 1, (len(text) - 1, len(text)))
                key(display, "x")
                edited = text[:-1] + "x"
                verify(edited, len(text))
                if file.read_bytes() != disk_bytes(text):
                    raise RuntimeError("Unrequested disk change")
                save(edited)
                key(display, "z", "Control_L")
                key(display, "Home", "Control_L")
                verify(text, 0)
                save(text)
                key(display, "a", "Control_L")
                verify(text, len(text), (0, len(text)))
                print(f"Verified {len(text)} wrapped characters, end edit, undo, saves and "
                      f"global selection. Viewport {args.viewport}")
                return
            if args.mixed or args.click_type:
                for word in ("שלום", "مرحبا"):
                    start = text.index(word)
                    # Ask for the first source letter. Its left edge is the
                    # insertion point after it in a right-to-left run.
                    cells = [
                        Atspi.Text.get_character_extents(editor, start + i, Atspi.CoordType.WINDOW)
                        for i in range(len(word))
                    ]
                    if any(left.x <= right.x or left.y != right.y or right.width <= 0
                           for left, right in zip(cells, cells[1:])):
                        raise RuntimeError(f"Expected descending source bounds for {word}")
                    cell = cells[0]
                    print("Visual cell", word, cell.x, cell.y, cell.width, cell.height, flush=True)
                    if not (0 < cell.x < 1320 and 0 < cell.y < 880 and cell.width > 0):
                        raise RuntimeError("Missing visual character bounds")
                    time.sleep(0.6)
                    if args.click_type:
                        # Queue the complete gesture while only our disposable
                        # child is stopped. XSync confirms Xvfb received it.
                        import signal
                        app.send_signal(signal.SIGSTOP)
                        try:
                            _, status = os.waitpid(app.pid, os.WUNTRACED)
                            if not os.WIFSTOPPED(status):
                                raise RuntimeError("Test child exited")
                            XT.XTestFakeMotionEvent(display, -1, cell.x, cell.y + cell.height // 2, 0)
                            for down in (1, 0):
                                XT.XTestFakeButtonEvent(display, 1, down, 0)
                            ui.key("x")
                            X.XSync(display, 0)
                        finally:
                            app.send_signal(signal.SIGCONT)
                        edited = text[:start + 1] + "x" + text[start + 1:]
                    else:
                        ui.click(cell.x, cell.y + cell.height // 2)
                        verify(text, start + 1)
                        key(display, "Left")
                        verify(text, start + 2)
                        key(display, "Right")
                        verify(text, start + 1)
                        key(display, "Left", "Shift_L")
                        verify(text, start + 2, (start + 1, start + 2))
                        key(display, "Right")
                        verify(text, start + 1)
                        key(display, "Left", "Shift_L")
                        verify(text, start + 2, (start + 1, start + 2))
                        key(display, "x")
                        edited = text[:start + 1] + "x" + text[start + 2:]
                    verify(edited, start + 2)
                    if file.read_bytes() != disk_bytes(text):
                        raise RuntimeError("Unrequested disk change")
                    save(edited)
                    key(display, "z", "Control_L")
                    key(display, "Home", "Control_L")
                    editor = verify(text, 0)
                    save(text)
                action = "queued click and insertion" if args.click_type else "hit, range and replacement"
                print(f"Verified Hebrew and Arabic {action}, save and undo. Viewport {args.viewport}")
                return
            if args.wayland_ime:
                captures = os.environ.get("QT_IME_CAPTURE_DIR")
                if captures:
                    Path(captures).mkdir(parents=True, exist_ok=True)
                def capture_full(label):
                    if captures:
                        sp.run(["grim", str(Path(captures) / (label + ".png"))],
                               env=env, check=True)
                def sample():
                    display.check()
                    return sp.check_output(
                        ["grim", "-g", region, "-t", "ppm", "-"], env=env
                    )

                def await_candidate(expected):
                    deadline = time.monotonic() + 4
                    while time.monotonic() < deadline:
                        current = sample()
                        if expected is None:
                            changed = sum(a != b for a, b in zip(before, current))
                            if changed > 300:
                                return current
                        elif current == expected:
                            return current
                        time.sleep(0.1)
                    capture_full("candidate-failed")
                    raise RuntimeError("Unexpected Wayland candidate rendering")

                for end in [0, text.index(" שלום")]:
                    # Select backwards so both compositions start at the same caret.
                    for _ in range(end):
                        key(display, "Right")
                    for _ in range(end):
                        key(display, "Left", "Shift_L")
                    selection = (0, end) if end else None
                    editor = verify(text, 0, selection)
                    # Selection controls can change the toolbar height.
                    # Re-read the bounds after each selection is established.
                    cell = Atspi.Text.get_character_extents(editor, 0, Atspi.CoordType.SCREEN)
                    if cell.x < 0 or cell.y < 0 or cell.width <= 0 or cell.height <= 0:
                        raise RuntimeError(f"Missing first-character screen bounds: {cell}")
                    region = f"{cell.x + 3},{cell.y + cell.height + 2} 140x21"
                    print("Wayland first character and candidate region:",
                          cell.x, cell.y, cell.width, cell.height, region, flush=True)
                    before = sample()
                    capture_full("before")
                    shown = None
                    for action in [b"x", b"c"]:
                        display.check()
                        compose(b"p")
                        shown = await_candidate(shown)
                        capture_full("candidate")
                        verify(text, 0, selection)
                        if file.read_bytes() != disk_bytes(text):
                            raise RuntimeError("Preedit modified the file")
                        display.check()
                        compose(action)
                        if action == b"x":
                            await_candidate(before)
                            verify(text, 0, selection)
                    edited = "日本" + text[end:]
                    verify(edited, 2)
                    save(edited)
                    key(display, "z", "Control_L")
                    save(text)
                    key(display, "Home")
                    verify(text, 0)
                print(f"Verified Wayland insertion and selection preedit, cancellation, "
                      f"commit, save and undo. Viewport {args.viewport}")
                return
            if args.orca:
                previous = None
                samples = []
                route = [0, 1, 2, 1, 0, 1, 0] if args.reader_events else [0, 1, 0]
                lines = text.splitlines(keepends=True)
                offsets = [sum(map(len, lines[:line])) for line in route]
                for step, offset in enumerate(offsets):
                    direction = None if not step else "Down" if offset > offsets[step - 1] else "Up"
                    if direction:
                        key(display, direction)
                        verify(text, offset)
                    time.sleep(1)
                    if args.speech_pcm:
                        audio = Path(tmp) / "voice.raw"
                        current = audio.read_bytes() if audio.exists() else b""
                        # Allow both append and reopen/truncate between utterances.
                        chunk = current[len(previous):] if previous and current.startswith(previous) else current
                        samples.append(sum(b != 0 for b in chunk))
                        previous = current
                reader.terminate()
                reader.wait(timeout=6)
                transcript = log.read_text(errors="replace")
                if args.reader_events:
                    summary = reader_event_summary(transcript, text, offsets, samples, file.name)
                    print(json.dumps(summary, separators=(",", ":")), flush=True)
                    check_reader_events(transcript, text, offsets,
                                        initial_end=args.formatted and not args.immediate_home, filename=file.name)
                first, second = text.splitlines()[:2]
                for channel in ["SPEECH OUTPUT: ", "SPEECH DISPATCHER: Speaking "]:
                    rest = transcript
                    for sentence in [first, second, first]:
                        _, found, rest = rest.partition(f"{channel}'{sentence}\n")
                        if not found:
                            observed = [
                                "first" if first in line else "second"
                                for line in transcript.splitlines()
                                if channel in line and (first in line or second in line)
                            ]
                            raise RuntimeError(
                                f"Missing or out-of-order line for {channel}, observed {observed}"
                            )
                if args.speech_pcm:
                    if len(samples) != len(offsets) or min(samples) < 1024:
                        raise RuntimeError(f"Insufficient nonzero speech bytes at {offsets}: {samples}")
                    print(f"Nonzero PCM bytes at {offsets}: {samples}")
                if file.read_bytes() != disk_bytes(text):
                    raise RuntimeError("Screen reader navigation changed the file")
                print(f"Orca and Speech Dispatcher received the expected lines in order "
                      f"at offsets {offsets}. Viewport {args.viewport}")
                return
            if args.ibus:
                sp.run(["ibus", "engine", "table:cangjie5"], env=env, check=True)
                time.sleep(0.75)
                for end in ([0, text.index(" שלום")] if args.ime_link else [0]):
                    for _ in range(end):
                        key(display, "Right")
                    for _ in range(end):
                        key(display, "Left", "Shift_L")
                    selection = (0, end) if end else None
                    verify(text, 0, selection)
                    for commit in [False, True]:
                        key(display, "a")
                        time.sleep(0.45)
                        verify(text, 0, selection)
                        if file.read_bytes() != disk_bytes(text):
                            raise RuntimeError("Preedit modified the file")
                        key(display, "space" if commit else "Escape")
                        time.sleep(0.4)
                        if not commit:
                            verify(text, 0, selection)
                    edited = "日" + text[end:]
                    verify(edited, 1)
                    save(edited)
                    key(display, "z", "Control_L")
                    verify(text, 0, selection)
                    save(text)
                print(f"Verified Cangjie preedit, cancellation, commit, save and undo. "
                      f"Viewport {args.viewport}")
                return
            start = text.index("שלום")
            end = text.index(" end")

            def select_phrase():
                # The first source letter starts on the right of the
                # Hebrew run. Walk there in visual order before extending.
                for _ in range(start + len("שלום")):
                    key(display, "Right")
                verify(text, start)
                for offset in range(start + 1, end + 1):
                    key(display, "Right", "Shift_L")
                    verify(text, offset, (start, offset))

            select_phrase()
            key(display, "x")
            edited = text[:start] + "x" + text[end:]
            verify(edited, start + 1)
            if file.read_bytes() != disk_bytes(text):
                raise RuntimeError("Unrequested disk change")
            save(edited)
            key(display, "z", "Control_L")
            if args.mutter:
                # Undo restores the text. Its cursor is the one from the
                # previous egui checkpoint, which can predate selection.
                key(display, "Home", "Control_L")
                verify(text, 0)
                select_phrase()
            save(text)
            key(display, "a", "Control_L")
            verify(text, len(text), (0, len(text)))
            if args.mutter:
                key(display, "Home", "Control_L")
                verify(text, 0)
                key(display, "End", "Control_L")
                verify(text, len(text))
                if file.read_bytes() != disk_bytes(text):
                    raise RuntimeError("Selection changed saved bytes")
            print(f"Verified {len(text)} characters, selection {start}–{end}, "
                  f"replacement, undo and saved bytes. Viewport {args.viewport}")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("--chunk", action="store_true", help="Put a Hebrew word across two AccessKit runs")
    parser.add_argument("--viewport", action="store_true")
    parser.add_argument("--ime-link", action="store_true",
                        help="Compose inside bold linked prose and verify CRLF Markdown")
    parser.add_argument("--formatted", action="store_true",
                        help="Verify the Page projection against formatted Markdown bytes")
    parser.add_argument("--wayland", action="store_true", help="Use private headless Sway")
    parser.add_argument("--immediate-home", action="store_true",
                        help="Send Home as soon as focus arrives, before checking the starting caret")
    parser.add_argument("--reader-events", action="store_true",
                        help="Verify per-caret Orca 50 announcements on private GNOME")
    parser.add_argument("--speech-pcm", action="store_true", help="Check private ALSA speech output with --orca")
    parser.add_argument("--outer-orca", action="store_true",
                        help="Run Orca on the outer Xvfb seat with --wayland --orca")
    group = parser.add_mutually_exclusive_group()
    group.add_argument("--wrapped", action="store_true",
                       help="Edit and select a long single paragraph across distant rows")
    group.add_argument("--late-access", action="store_true",
                       help="Enable private AT-SPI only after the draft is open")
    group.add_argument("--click-type", action="store_true", help="Queue X11 click and typing together")
    group.add_argument("--mixed", action="store_true", help="Check partial RTL word hits on private X11")
    group.add_argument("--orca", action="store_true", help="Verify Orca speech with null audio")
    group.add_argument("--wayland-ime", type=Path, metavar="XML",
                       help="Test native composition using input-method-unstable-v2.xml")
    parser.add_argument("--focus-passage", action="store_true", help="Check only the selected line in Focus with --make-checklist")
    group.add_argument("--make-checklist", action="store_true", help="Turn a paragraph into a task and back")
    group.add_argument("--checklist", action="store_true", help="Select and reopen a Markdown task in Page")
    group.add_argument("--numbered-checklist", action="store_true", help="Select and toggle a numbered Markdown task in Page")
    group.add_argument("--nested-checklist", action="store_true", help="Select and toggle an indented Markdown task in Page")
    group.add_argument("--word-edges", action="store_true", help="Delete styled words in a heading and a link")
    group.add_argument("--hard-breaks", action="store_true", help="Select and join Markdown hard breaks in Page")
    group.add_argument("--ibus", action="store_true", help="Exercise native XIM with IBus Cangjie 5")
    parser.add_argument("--mutter", action="store_true", help="Use headless GNOME Wayland")
    args = parser.parse_args()
    if args.focus_passage and not args.make_checklist:
        parser.error("--focus-passage requires --make-checklist")
    if (args.make_checklist or args.checklist or args.nested_checklist or args.numbered_checklist) and (not args.formatted or args.wrapped):
        parser.error("--checklist requires --formatted without --wrapped")
    if args.word_edges and not args.formatted:
        parser.error("--word-edges requires --formatted")
    if args.hard_breaks and (not args.formatted or args.wrapped):
        parser.error("--hard-breaks requires --formatted without --wrapped")
    if args.ime_link and not (args.formatted and (args.ibus or args.wayland_ime)):
        parser.error("--ime-link requires --formatted and either --ibus or --wayland-ime")
    if args.viewport and args.formatted:
        parser.error("--viewport is a source editor check, --formatted requires Page")
    if args.chunk and not (args.mixed or args.click_type):
        parser.error("--chunk requires --mixed or --click-type")
    if args.mutter:
        if args.outer_orca or args.wayland_ime or args.wayland:
            parser.error("--mutter uses its own native Wayland seat")
        args.wayland = True
    if args.wayland_ime and not args.wayland:
        parser.error("--wayland-ime requires --wayland")
    if args.immediate_home and not args.reader_events:
        parser.error("--immediate-home requires --reader-events")
    if args.reader_events and not (args.mutter and args.orca):
        parser.error("--reader-events requires --mutter --orca")
    if args.speech_pcm and not args.orca:
        parser.error("--speech-pcm requires --orca")
    if args.outer_orca and not (args.wayland and args.orca):
        parser.error("--outer-orca requires --wayland --orca")
    if args.wayland and (args.mixed or args.click_type):
        parser.error("--mixed and --click-type use X11 pointer input")
    if args.wayland and args.late_access:
        parser.error("Late activation uses private X11")
    if args.wayland and args.ibus:
        parser.error("The IBus check uses XIM and needs X11")
    args.binary = args.binary.resolve(strict=True)
    if os.environ.get("QT_PRIVATE_EDITOR_BUS") == "1":
        run(args)
    else:
        if args.viewport:
            with args.binary.open("rb") as binary, mmap.mmap(
                binary.fileno(), 0, access=mmap.ACCESS_READ
            ) as image:
                if image.find(b"QT_EDITOR_VIEWPORT") < 0:
                    parser.error("--viewport needs an editor-load-probe build")
        with tempfile.TemporaryDirectory() as home:
            env = dict(PATH=os.environ["PATH"] if args.wayland else "/usr/bin:/bin", HOME=home, XDG_RUNTIME_DIR=home,
                       GSETTINGS_BACKEND="memory", LANG="C.UTF-8", QT_PRIVATE_EDITOR_BUS="1")
            if args.mutter:
                env.update(GIO_USE_VFS="local")
            if os.environ.get("QT_IME_CAPTURE_DIR"):
                env["QT_IME_CAPTURE_DIR"] = os.environ["QT_IME_CAPTURE_DIR"]
            sys.exit(sp.call(["dbus-run-session", "--", sys.executable, __file__,
                              *sys.argv[1:]], env=env))
