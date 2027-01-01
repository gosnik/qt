"""Check governed Memory and idle review navigation on a private Xvfb display."""
import argparse
import csv
import fcntl
import io
from datetime import datetime, timezone
import json
import os
from pathlib import Path
import sqlite3
import subprocess
import tempfile
import time

from qt_xvfb import Desktop, XT, X, child, fingerprint, private_display, window


def seed(cli, env, project, home):
    def command(*args):
        return json.loads(subprocess.check_output(
            [cli, "memory", *args, "--json"], cwd=project, env=env, text=True
        ))
    first = command("remember", "First candidate evidence", "--status", "candidate",
                    "--source-uri", "qt-session://fixture-session/turn/1")["id"]
    second = command("remember", "Second candidate evidence", "--status", "candidate",
                     "--source-uri", (project / "evidence.md").as_uri())["id"]
    db = home / "memory" / "memory.sqlite3"
    with sqlite3.connect(db) as connection:
        scope = connection.execute("SELECT scope_key FROM memories WHERE id=?", (first,)).fetchone()[0]
        scope = scope.replace("exact|", "repository|", 1)
        connection.execute("UPDATE memories SET scope_key=?, scope_kind='repository' WHERE id IN (?,?)",
                           (scope, first, second))
        now = int(time.time() * 1000)
        for i, (mid, uri) in enumerate(((first, "qt-session://fixture-session/turn/1"),
                                        (second, (project / "evidence.md").as_uri()))):
            sid = f"source_fixture_{i}"
            connection.execute("UPDATE memories SET source_id=? WHERE id=?", (sid, mid))
            connection.execute("INSERT INTO sources VALUES (?,?,?,?,?,?,?,?,?,?,?,?)",
                               (sid, scope, "manual", uri, "", f"Fixture source {i}", "working",
                                "unknown", 1, now, now, now))
            connection.execute("INSERT INTO source_events VALUES (?,?,?,?,?,?,?,?)",
                               (f"event_{i}", scope, sid, "import", "recorded", "", "Fixture evidence", now))
        connection.execute("INSERT INTO graph_edges VALUES (?,?,?,?,?,?,?,?)",
                           ("edge_fixture", scope, first, second, "related", 0.9, "fixture", now))
        for i, mid in enumerate((first, second, first)):
            uri = "qt-session://fixture-session/turn/1" if mid == first else (project / "evidence.md").as_uri()
            values = dict(id=f"review_fixture_{i}", scope_key=scope, kind="candidate_memory",
                          status="pending", priority="normal", reason=f"Inspect fixture {i}",
                          subject_id=mid, source_id="", source_type="manual", source_uri=uri,
                          source_hash="", source_span="", created_by="user", evidence_strength=1.0,
                          candidate_json=json.dumps({"version": 1, "kind": "general",
                                                     "payload": {"content": f"Proposed fixture {i}"}}),
                          decision="", decided_by="", decision_note="", tags_json="[]",
                          created_at=now, updated_at=now, decided_at=0)
            connection.execute("INSERT INTO review_items (" + ",".join(values) + ") VALUES (" +
                               ",".join("?" for _ in values) + ")", list(values.values()))
    command("review", "decide", "review_fixture_2", "reject", "--yes")
    return db


def check(binary, cli, output, settings_only=False):
    output.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory() as tmp, private_display(60) as (display, d):
        root = Path(tmp)
        home, project = root / "home", root / "project-first"
        home.mkdir()
        project.mkdir()
        (project / "evidence.md").write_text("Source evidence for candidate\n")
        env = dict(HOME=tmp, PATH=os.environ["PATH"], DISPLAY=display,
                   QT_CODING_AGENT_DIR=str(home), XDG_RUNTIME_DIR=tmp, WGPU_BACKEND="vulkan")
        (home / "models.json").write_text(json.dumps({"providers": {"openrouter": {
            "apiKey": "fixture", "baseUrl": "http://127.0.0.1:9"}}}))
        (home / "settings.json").write_text(json.dumps({"defaultProvider": "openrouter",
                                                       "defaultModel": "test/model",
                                                       "memory": {"enabled": True}}))
        sessions = home / "sessions"
        sessions.mkdir()
        stamp = datetime.now(timezone.utc).isoformat()
        (sessions / "fixture-session.jsonl").write_text(
            json.dumps({"type": "session", "version": 3, "id": "fixture-session",
                        "timestamp": stamp, "cwd": str(project)}) + "\n" +
            json.dumps({"type": "message", "id": "message1", "parentId": None, "timestamp": stamp,
                        "message": {"role": "user", "content": "Fixture session evidence"}}) + "\n"
        )
        db = seed(cli, env, project, home)
        with child([binary, "--cwd", project, "--no-extensions", "--model", "openrouter/test/model"],
                   env=env, cwd=project) as app:
            ui = Desktop(d, window(display, app))
            time.sleep(3)

            def shot(name):
                time.sleep(0.8)
                path = output / (name + ".png")
                subprocess.run(["import", "-display", display, "-window", hex(ui.win), path], check=True)
                return subprocess.check_output(["tesseract", path, "stdout"], text=True,
                                               stderr=subprocess.DEVNULL).lower()

            def wheel(button, count=12):
                for _ in range(count):
                    XT.XTestFakeButtonEvent(d, button, 1, 0)
                    XT.XTestFakeButtonEvent(d, button, 0, 0)
                X.XFlush(d)
                time.sleep(0.5)

            def click_label(label, dy=0):
                time.sleep(0.5)
                path = output / "_locate.png"
                subprocess.run(["import", "-display", display, "-window", hex(ui.win), path], check=True)
                words = label.lower().split()
                for mode in ([], ["--psm", "6"]):
                    rows = list(csv.DictReader(io.StringIO(subprocess.check_output(
                        ["tesseract", path, "stdout", *mode, "tsv"], text=True,
                        stderr=subprocess.DEVNULL)), delimiter="\t"))
                    rows = [r for r in rows if r["level"] == "5" and r["text"].strip()]
                    for i in range(len(rows) - len(words) + 1):
                        group = rows[i:i + len(words)]
                        if [r["text"].lower() for r in group] == words:
                            first = group[0]
                            ui.click(int(first["left"]) + int(first["width"]) // 2,
                                     int(first["top"]) + int(first["height"]) // 2 + dy)
                            return
                raise AssertionError(f"Visible control not found: {label}")

            def key_combo(*keys):
                codes = [X.XKeysymToKeycode(d, X.XStringToKeysym(key.encode())) for key in keys]
                for code in codes:
                    XT.XTestFakeKeyEvent(d, code, 1, 0)
                for code in reversed(codes):
                    XT.XTestFakeKeyEvent(d, code, 0, 0)
                X.XFlush(d)

            def type_text(text):
                for ch in text:
                    ui.key({"/": "slash", " ": "space", "-": "minus"}.get(ch, ch))
                    time.sleep(0.025)

            if settings_only:
                ui.click(480, 255)
                ui.click(480, 255)
                time.sleep(0.7)
                shot("settings-only-open")
                ui.key("k", "Control_L")
                time.sleep(0.5)
                type_text("memory")
                time.sleep(0.7)
                shot("settings-only-palette")
                ui.key("Return")
                time.sleep(0.6)
                ui.click(966, 812)
                time.sleep(0.8)
            else:
                # Keep the user's unsent text in place while a new review arrives.
                ui.click(1038, 105)
                ui.click(1050, 750)
                type_text("draft in progress")
                with sqlite3.connect(db) as connection:
                    cols = [row[1] for row in connection.execute("PRAGMA table_info(review_items)")]
                    row = list(connection.execute("SELECT * FROM review_items WHERE id='review_fixture_0'").fetchone())
                    row[cols.index("id")] = "review_fixture_new"
                    row[cols.index("reason")] = "New idle fixture"
                    connection.execute("INSERT INTO review_items VALUES (" + ",".join("?" for _ in row) + ")", row)
                time.sleep(6)
                typing = shot("typing")
                assert "draft in progre" in typing, typing
                ui.key("a", "Control_L")
                ui.key("BackSpace")
                time.sleep(6)
                ui.click(150, 23)
                menu = shot("idle-menu")
                assert "new or due" in menu, menu
                ui.click(165, 50)
                opened = shot("idle-open")
                assert "memory" in opened, opened
                ui.click(150, 23)
                cleared = shot("idle-cleared")
                assert "new or due" not in cleared, cleared
                ui.key("Escape")
                ui.click(1155, 145)
                inbox = shot("inbox")
                assert "inspect fixture" in inbox, inbox
                ui.click(1100, 306)
                detail = shot("detail")
                assert "proposed wording" in detail, detail
                # Click inside the editable proposal, then request a preview.
                click_label("Proposed wording", dy=24)
                ui.key("a", "Control_L")
                type_text("revised candidate")
                key_combo("Control_L", "Shift_L", "F9")
                time.sleep(0.8)
                wheel(5, 10)
                preview = shot("preview")
                assert "decision preview" in preview and "revised candidate" in preview, preview
                click_label("Confirm this decision")
                receipt = shot("confirmed")
                with sqlite3.connect(db) as connection:
                    accepted = connection.execute(
                        "SELECT COUNT(*) FROM review_items WHERE id LIKE 'review_fixture_%' AND status='accepted'"
                    ).fetchone()[0]
                    revised = connection.execute(
                        "SELECT COUNT(*) FROM memories WHERE content='revised candidate'"
                    ).fetchone()[0]
                assert accepted == 1 and revised == 1, receipt
                wheel(4)
                click_label("History")
                history = shot("history")
                assert "review" in history, history
                wheel(4, 35)
                click_label("History")
                wheel(4, 35)
                ui.click(1050, 240)
                type_text("inspect fixture 0")
                filtered = shot("review-filter")
                assert "inspect fixture 0" in filtered and "new idle fixture" not in filtered, filtered
                ui.key("a", "Control_L")
                ui.key("BackSpace")
                time.sleep(0.6)
                ui.click(949, 306)
                ui.click(949, 333)
                click_label("Preview batch approval")
                batch = shot("batch-preview")
                assert "batch preview" in batch, batch
                click_label("Memories")
                shot("memories")
                ui.click(970, 274)
                graph = shot("graph")
                assert "visible links" in graph, graph
                # Search to one node before entering graph so its location is stable.
                ui.click(960, 274)
                time.sleep(0.4)
                ui.click(1050, 240)
                type_text("First candidate")
                ui.click(1255, 244)
                time.sleep(0.8)
                ui.click(970, 274)
                shot("graph-filtered")
                click_label("Accessible graph nodes")
                click_label("First candidate evidence")
                shot("graph-detail")
                wheel(5, 7)
                click_label("Inspect source and events")
                source = shot("source")
                if "open source session" not in source:
                    wheel(5, 7)
                    shot("source-scrolled")
                click_label("Open source session")
                session = shot("session")
                assert "fixture session evidence" in session, session
                # Return to the persistent Memory tab after visiting the session.
                ui.click(1100, 66)
                ui.click(1290, 300)
                wheel(4, 35)
                shot("memory-reopened")
                click_label("Context pack")
                ui.click(1050, 240)
                ui.key("a", "Control_L")
                type_text("candidate")
                click_label("Build preview")
                context = shot("context")
                assert "tokens" in context, context
                click_label("Operations")
                click_label("Audit log")
                shot("operations")
            click_label("Settings")
            shot("settings")
            click_label("Automatic recall")
            XT.XTestFakeMotionEvent(d, -1, 1160, 800, 0)
            X.XFlush(d)
            wheel(5, 80)
            time.sleep(0.8)
            settings_file = home / "settings.json"
            original_settings = settings_file.read_bytes()
            # Rust File::lock uses flock on Linux. Keep the worker waiting
            # while exercising a separate shell control.
            with (home / "settings.json.lock").open("a+b") as lock:
                fcntl.flock(lock, fcntl.LOCK_EX)
                click_label("Save validated settings")
                shot("settings-lock-wait")
                assert settings_file.read_bytes() == original_settings
                ui.click(1260, 23)
                menu = shot("settings-lock-menu")
                assert "show panel" in menu and "reset layout" in menu, menu
                ui.key("Escape")
                settings_file.write_text("{ malformed settings")
                fcntl.flock(lock, fcntl.LOCK_UN)
            XT.XTestFakeMotionEvent(d, -1, 1305, 400, 0)
            X.XFlush(d)
            wheel(4, 100)
            time.sleep(1)
            failed = shot("settings-save-failed")
            notice = output / "_notice.png"
            subprocess.run(["convert", output / "settings-save-failed.png", "-crop",
                            "390x190+930+80", "-resize", "1170x570", notice], check=True)
            failed_notice = subprocess.check_output(["tesseract", notice, "stdout"], text=True,
                                                    stderr=subprocess.DEVNULL).lower()
            assert "could not save settings" in failed_notice and "key must be" in failed_notice, failed_notice
            assert settings_file.read_text() == "{ malformed settings"
            settings_file.write_bytes(original_settings)
            wheel(5, 100)
            time.sleep(0.8)
            click_label("Save validated settings")
            shot("settings-saved")
            settings = json.loads((home / "settings.json").read_text())
            assert settings["memory"]["automaticRecall"] is False, settings
        with child([binary, "--cwd", project, "--no-extensions", "--model", "openrouter/test/model"],
                   env=env, cwd=project) as app:
            ui = Desktop(d, window(display, app))
            time.sleep(2)
            ui.click(150, 23)
            shot("restarted")
            ui.click(1100, 66)
            click_label("Settings")
            restarted = shot("settings-restarted")
            assert "automatic recall" in restarted, restarted
    print(f"Memory desktop probe passed: {fingerprint(binary)}; evidence in {output}")


def check_capture(binary, output):
    output.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory() as tmp, private_display(60) as (display, d):
        home, project = Path(tmp)/"home", Path(tmp)/"project-first"
        home.mkdir()
        project.mkdir()
        settings = home/"settings.json"
        settings.write_text(json.dumps({"memory":{"enabled":True,"futureMemory":{"value":7},"capture":{"futureCapture":{"value":9}}}}))
        env = dict(HOME=tmp, PATH=os.environ["PATH"], DISPLAY=display,
                   QT_CODING_AGENT_DIR=str(home), XDG_RUNTIME_DIR=tmp, WGPU_BACKEND="vulkan")
        def navigate(ui):
            time.sleep(2)
            ui.key("k","Control_L")
            time.sleep(.6)
            for ch in "memory":
                ui.key(ch)
            ui.key("Return")
            time.sleep(.6)
            ui.click(966,925)
            time.sleep(1)
            ui.click(1100,66)
            time.sleep(.6)
            locate(ui, "Settings")
        def capture(ui, name):
            path=output/(name+".png")
            subprocess.run(["import","-display",display,"-window",hex(ui.win),path],check=True)
            return path
        def locate(ui, label):
            for _ in range(30):
                time.sleep(.5)
                path=capture(ui,"_locate")
                rows=list(csv.DictReader(io.StringIO(subprocess.check_output(
                    ["tesseract",path,"stdout","tsv"],text=True,stderr=subprocess.DEVNULL)),delimiter="\t"))
                words=label.lower().split()
                for i in range(len(rows)-len(words)+1):
                    group=rows[i:i+len(words)]
                    if [r["text"].lower() for r in group]==words:
                        r=group[0]
                        ui.click(int(r["left"])+int(r["width"])//2,int(r["top"])+int(r["height"])//2)
                        return int(r["left"])+int(r["width"])//2, int(r["top"])+int(r["height"])//2
                for _ in range(4):
                    XT.XTestFakeButtonEvent(d,5,1,0)
                    XT.XTestFakeButtonEvent(d,5,0,0)
                X.XFlush(d)
            raise AssertionError("Missing "+label)
        def launch():
            return child([binary,"--cwd",project,"--no-extensions"],env=env,cwd=project)
        with launch() as app:
            ui=Desktop(d,window(display,app))
            X.XResizeWindow(d,ui.win,1320,990)
            X.XFlush(d)
            navigate(ui)
            x,y=locate(ui,"Capture prompt")
            ui.click(x+40,y+55)
            capture(ui,"prompt-open")
            # Replace the focused prompt with actual multiline text.
            ui.key("a","Control_L")
            for ch in "Keep evidence":
                ui.key("space" if ch==" " else ch.lower(),"Shift_L" if ch.isupper() else None)
            ui.key("Return")
            for ch in "Use citations":
                ui.key("space" if ch==" " else ch.lower(),"Shift_L" if ch.isupper() else None)
            locate(ui,"Save validated settings")
            time.sleep(2)
            saved=json.loads(settings.read_text())["memory"]
            assert saved["capture"]["systemPrompt"]=="Keep evidence\nUse citations"
            assert saved["futureMemory"]=={"value":7} and saved["capture"]["futureCapture"]=={"value":9}
            assert "timeoutMs" not in saved["capture"] and "automaticRecall" not in saved
            capture(ui,"saved")
        with launch() as app:
            ui=Desktop(d,window(display,app))
            X.XResizeWindow(d,ui.win,1320,990)
            X.XFlush(d)
            navigate(ui)
            locate(ui,"Capture prompt")
            capture(ui,"restored")
            locate(ui,"Reset to default")
            locate(ui,"Save validated settings")
            time.sleep(2)
            assert "systemPrompt" not in json.loads(settings.read_text())["memory"]["capture"]
            capture(ui,"reset")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("cli", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--settings-only", action="store_true")
    parser.add_argument("--capture-only", action="store_true")
    args = parser.parse_args()
    if args.capture_only:
        check_capture(args.binary.resolve(strict=True), args.output.resolve())
    else:
        check(args.binary.resolve(strict=True), args.cli.resolve(strict=True), args.output.resolve(), args.settings_only)
