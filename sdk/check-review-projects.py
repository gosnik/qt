"""Isolated Linux desktop cross-project review and recovery gate."""
import argparse
import csv
import importlib.util
import io
import json
import os
from pathlib import Path
import subprocess
import tempfile
import threading
import time
from http.server import ThreadingHTTPServer

from qt_xvfb import Desktop, X, XT, child, fingerprint, private_display, window

spec = importlib.util.spec_from_file_location("review_fixture", Path(__file__).with_name("check-tool-review.py"))
fixture = importlib.util.module_from_spec(spec)
spec.loader.exec_module(fixture)


def check(binary, output, rollback=False, unopened=False):
    output.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory() as tmp, private_display(60) as (display, d), ThreadingHTTPServer(("127.0.0.1", 0), fixture.Provider) as server:
        server.calls = []
        threading.Thread(target=server.serve_forever, daemon=True).start()
        root = Path(tmp)
        a, b, home = (root / n for n in ("project-first", "project-second", "qt"))
        for p in (a, b, home):
            p.mkdir()
        for p in (a, b):
            for name in "AB":
                (p / (name + ".rs")).write_text("before\nold" + name + "\nafter\n")
        if rollback:
            # Force a late publication failure while another editor saves A.
            # B provides enough time for the independent writer to observe A.
            (a/"B.rs").write_text("oldB\n" + "filler " * 30000 + "\n")
            (a/"C.rs").write_text("oldC\n")
            server.rollback_patch = "*** Begin Patch\n" + "".join(
                f"*** Update File: {n}.rs\n@@\n-old{n}\n+NEW{n}\n" for n in "ABC"
            ) + "*** End Patch\n"
        initial = {p / (name + ".rs"): (p / (name + ".rs")).read_bytes() for p in (a,b) for name in "AB"}
        (home / "models.json").write_text(json.dumps({"providers":{"openrouter":{"apiKey":"fixture","baseUrl":f"http://127.0.0.1:{server.server_port}"}}}))
        (home / "settings.json").write_text(json.dumps({"defaultProvider":"openrouter","defaultModel":"test/model","retry":{"enabled":False}}))
        env = dict(HOME=tmp, PATH=os.environ["PATH"], DISPLAY=display, QT_CODING_AGENT_DIR=str(home), XDG_RUNTIME_DIR=tmp, WGPU_BACKEND="vulkan")
        def launch(p):
            return child([binary, "--cwd", p, "--no-extensions", "--queue-mutations", "--model", "openrouter/test/model"], env=env, cwd=p)
        ui = None
        count = 0
        def shot(name):
            time.sleep(.6)
            path = output / (name + ".png")
            subprocess.run(["import", "-display", display, "-window", hex(ui.win), path], check=True)
            return path
        def labels(name="screen"):
            return subprocess.check_output(["tesseract", shot(name), "stdout"], stderr=subprocess.DEVNULL, text=True)
        def companion(name):
            # Whole-window segmentation can drop the low-contrast target
            # after “Review requested”. Read the entire right dock at 3x.
            image = subprocess.check_output([
                "convert", shot(name), "-gravity", "East", "-crop", "410x+0+0",
                "+repage", "-resize", "300%", "-colorspace", "Gray", "-negate",
                "-contrast-stretch", "1%x1%", "png:-",
            ])
            return subprocess.check_output(
                ["tesseract", "stdin", "stdout", "--psm", "6"],
                input=image, stderr=subprocess.DEVNULL,
            ).decode()

        def click(label, occurrence=0):
            nonlocal count
            count += 1
            path = shot(f"locate-{count:02}")
            tsv = subprocess.check_output(["tesseract", path, "stdout", "tsv"], stderr=subprocess.DEVNULL, text=True)
            words = list(csv.DictReader(io.StringIO(tsv), delimiter="\t"))
            wanted = label.lower().split()
            matches = []
            for i in range(len(words)-len(wanted)+1):
                if [w["text"].lower().strip(".,…") for w in words[i:i+len(wanted)]] == wanted:
                    w=words[i]
                    matches.append((int(w["left"])+int(w["width"])//2, int(w["top"])+int(w["height"])//2))
            if len(matches)<=occurrence:
                raise AssertionError(f"Missing {label} [{occurrence}] in {path}")
            ui.click(*matches[occurrence])
            time.sleep(.5)
        def type_text(s):
            for ch in s:
                if ch.isupper():
                    ui.key(ch.lower(), "Shift_L")
                else:
                    ui.key({" ":"space",".":"period","/":"slash","-":"minus","_":"minus"}.get(ch,ch), "Shift_L" if ch=="_" else None)
                time.sleep(.015)
        def submit(s, calls):
            ui.click(1036,105)
            time.sleep(.6)
            ui.click(1100,850)
            type_text(s)
            ui.key("Return")
            for _ in range(100):
                if len(server.calls)>=calls:
                    time.sleep(1)
                    return
                time.sleep(.2)
            raise AssertionError(f"Expected {calls} calls, got {len(server.calls)}")
        def attach(app):
            nonlocal ui
            ui=Desktop(d,window(display,app))
            X.XResizeWindow(d,ui.win,1320,990)
            X.XFlush(d)
            time.sleep(1.5)
        if unopened:
            with launch(a) as app:
                attach(app)
                # Register B through the normal project-opening workflow.
                ctrl = X.XKeysymToKeycode(d, X.XStringToKeysym(b"Control_L"))
                key = X.XKeysymToKeycode(d, X.XStringToKeysym(b"o"))
                XT.XTestFakeKeyEvent(d, ctrl, 1, 0); X.XFlush(d); time.sleep(.15)
                XT.XTestFakeKeyEvent(d, key, 1, 0); XT.XTestFakeKeyEvent(d, key, 0, 0); X.XFlush(d); time.sleep(.15)
                XT.XTestFakeKeyEvent(d, ctrl, 0, 0); X.XFlush(d); time.sleep(.6)
                type_text(str(b))
                ui.key("Return")
                time.sleep(3)
                assert "project-second" in subprocess.check_output(
                    ["xwininfo", "-display", display, "-id", hex(ui.win)], text=True)
                submit("Edit B", 2)
                ui.click(195, 975)
                time.sleep(.7)
                pending = labels("b-pending-before-exit")
                assert "project-second" in pending and "Review" in pending, pending
                assert (b / "B.rs").read_bytes() == initial[b / "B.rs"]
            calls = len(server.calls)
            # Only A is loaded into this new process. B exists in the catalog.
            with launch(a) as app:
                attach(app)
                title = subprocess.check_output(["xwininfo", "-display", display, "-id", hex(ui.win)], text=True)
                assert "project-first" in title, title
                ui.click(195, 975)
                time.sleep(.7)
                queue = labels("unopened-b-queue")
                assert "project-second" in queue and "Interrupted review" in queue, queue
                click("Inspect")
                peek = labels("unopened-b-peek")
                assert "Interrupted review" in peek and "Jump" in peek, peek
                title = subprocess.check_output(["xwininfo", "-display", display, "-id", hex(ui.win)], text=True)
                assert "project-first" in title, "Peek unexpectedly opened B"
                assert len(server.calls) == calls
                assert all((p / (n + ".rs")).read_bytes() == initial[p / (n + ".rs")] for p in (a, b) for n in "AB")
                click("Jump")
                time.sleep(3)
                title = subprocess.check_output(["xwininfo", "-display", display, "-id", hex(ui.win)], text=True)
                assert "project-second" in title, title
                jumped = companion("unopened-b-jump")
                assert "Edit B" in jumped and "Review requested" in jumped and "edit B.rs" in jumped, jumped
                assert "Approve" not in jumped, jumped
                ui.click(1090, 105)  # Check the review panel for executable authority.
                review = companion("unopened-b-review-panel")
                assert "Diff and tests" in review and "Review proposed changes" in review, review
                assert "Approve" not in review, review
                assert len(server.calls) == calls
                assert all((p / (n + ".rs")).read_bytes() == initial[p / (n + ".rs")] for p in (a, b) for n in "AB")
            (output / "summary.json").write_text(json.dumps({
                "binary_sha256": fingerprint(binary), "provider_calls": calls,
                "b_unopened_at_restart": True, "peek_kept_a": True,
                "jump_opened_original_b_thread": True, "no_replay": True,
                "files_unchanged": True}, indent=2))
            server.shutdown()
            print("Unopened-project recovery gate passed")
            return
        with launch(a) as app:
            attach(app)
            submit("Edit A",2)
            if rollback:
                import fcntl
                ui.click(195,975)
                time.sleep(.7)
                ui.click(226,110)
                time.sleep(.7)
                click("Review")
                shot("review-patch")
                target = a/"A.rs"
                external = b"saved independently\n"
                def concurrent_save():
                    end = time.monotonic()+10
                    while time.monotonic()<end:
                        if b"NEWA" in target.read_bytes():
                            (a/"external").write_bytes(external)
                            (a/"external").replace(target)
                            return
                        time.sleep(.001)
                with (a/"C.rs").open("rb") as held:
                    fcntl.flock(held, fcntl.LOCK_EX)
                    writer = threading.Thread(target=concurrent_save)
                    writer.start()
                    click("Approve")
                    writer.join()
                    time.sleep(1)
                    result = labels("partial-recovery")
                assert target.read_bytes()==external, result
                assert (a/"B.rs").read_bytes()==initial[a/"B.rs"]
                assert (a/"C.rs").read_text()=="oldC\n"
                backup, = home.rglob("0.bak")
                assert backup.read_bytes()==initial[target]
                assert (backup.parent/"1.bak").read_bytes()==initial[a/"B.rs"]
                assert "partially applied" in result and "Recovery copies" in result, result
                assert "Undo" not in result
                (output/"summary.json").write_text(json.dumps({
                    "binary_sha256":fingerprint(binary), "saved_a":True,
                    "restored_b":True, "blocked_c":True, "recovery_visible":True,
                },indent=2))
                server.shutdown()
                print("Partial rollback gate passed")
                return
            # Defer the first project's request in Activity.
            ui.click(195,975)
            time.sleep(.7)
            ui.click(226, 110)
            time.sleep(.6)
            click("Defer")
            assert (a/"A.rs").read_bytes()==initial[a/"A.rs"]
            ui.click(438, 34)
            time.sleep(.5)
            ctrl = X.XKeysymToKeycode(d, X.XStringToKeysym(b"Control_L"))
            key = X.XKeysymToKeycode(d, X.XStringToKeysym(b"o"))
            XT.XTestFakeKeyEvent(d, ctrl, 1, 0); X.XFlush(d); time.sleep(.15)
            XT.XTestFakeKeyEvent(d, key, 1, 0); XT.XTestFakeKeyEvent(d, key, 0, 0); X.XFlush(d); time.sleep(.15)
            XT.XTestFakeKeyEvent(d, ctrl, 0, 0); X.XFlush(d); time.sleep(.6)
            shot("folder-open")
            type_text(str(b))
            shot("folder-typed")
            ui.key("Return")
            time.sleep(3)
            shot("folder-result")
            submit("Edit B",4)
            # A changed file must not be overwritten by an approved stale edit.
            external = b"external change\noldB\nafter\n"
            (b/"B.rs").write_bytes(external)
            ui.click(195,975)
            time.sleep(.7)
            ui.click(226,110)
            time.sleep(.7)
            click("Review")
            time.sleep(1)
            assert "B.rs" in labels("review-second")
            click("Approve")
            time.sleep(2)
            assert (b/"B.rs").read_bytes()==external, "stale approval overwrote external edit"
            assert "changed after review" in labels("conflict"), "Conflict refusal not displayed"
            ui.click(195,975)
            time.sleep(.8)
            shot("deferred-first")
            # Restore first's deferred request via the activity preview.
            ui.click(56, 69)
            time.sleep(.6)
            shot("all-activity")
            ui.click(226, 110)
            time.sleep(.6)
            click("Restore")
            ui.click(247, 69)
            time.sleep(.6)
            ui.click(226, 110)
            time.sleep(.6)
            ui.click(438, 34)
            time.sleep(.6)
            ui.click(165, 265)
            time.sleep(1)
            click("Reject")
            time.sleep(1)
            assert "Review proposed" in labels("rejected-first"), "Pending review did not clear after rejection"
            assert (a/"A.rs").read_bytes()==initial[a/"A.rs"]
            assert (b/"B.rs").read_bytes()==external
            # New pending request survives only as interrupted review on restart.
            info = subprocess.check_output(["xwininfo", "-display", display, "-id", hex(ui.win)], text=True)
            assert "project-first" in info, info
            submit("Edit A",6)
            assert (b/"A.rs").read_bytes()==initial[b/"A.rs"]
            ui.click(195,975)
            time.sleep(.7)
            assert "project-first" in (pending := labels("pending-before-exit")) and "Review" in pending, pending
        calls=len(server.calls)
        with launch(a) as app:
            attach(app)
            ui.click(195,975)
            time.sleep(.7)
            result=labels("restart-activity")
            assert "Interrupted review" in result, result
            assert len(server.calls)==calls
            assert (a/"A.rs").read_bytes()==initial[a/"A.rs"]
            assert (b/"A.rs").read_bytes()==initial[b/"A.rs"]
            assert (b/"B.rs").read_bytes()==external
        (output/"summary.json").write_text(json.dumps({"binary_sha256":fingerprint(binary),"provider_calls":calls,"deferred_first":True,"rejected_first":True,"external_conflict_preserved":True,"restart_no_replay":True},indent=2))
        server.shutdown()
    print("Cross-project review gate passed")


if __name__=="__main__":
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary",type=Path)
    parser.add_argument("output",type=Path)
    mode=parser.add_mutually_exclusive_group()
    mode.add_argument("--rollback",action="store_true")
    mode.add_argument("--unopened",action="store_true")
    args=parser.parse_args()
    check(args.binary.resolve(strict=True),args.output.resolve(),args.rollback,args.unopened)
