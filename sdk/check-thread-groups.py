"""Exercise cross-project Threads on an isolated Xvfb desktop."""
import argparse
import json
import os
from pathlib import Path
import subprocess
import tempfile
import time

from qt_xvfb import Desktop, child, fingerprint, private_display, window


def check(binary, out, actions=False):
    out.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory() as tmp, private_display(60) as (display, d):
        root = Path(tmp)
        home, first, second, sessions = (root / x for x in ("agent", "project-first", "project-second", "sessions"))
        for path in (home, first, second, sessions):
            path.mkdir()
        for id_, title, project in (("first", "First conversation", first),
                                    ("other", "Other conversation", second),
                                    ("recent", "Recent conversation", second),
                                    ("hidden", "Archived secret", second)):
            rows = [{"type": "session", "version": 3, "id": id_, "timestamp": "2026-01-01T00:00:00Z", "cwd": str(project)},
                    {"type": "session_info", "id": "name-" + id_, "parentId": None,
                     "timestamp": "2026-01-01T00:00:01Z", "name": title}]
            if id_ == "hidden":
                rows.append({"type": "message", "id": "hidden-message", "parentId": "name-hidden",
                             "timestamp": "2026-01-01T00:00:02Z", "message": {"role": "user", "content": "cobalt evidence only in message"}})
            if id_ == "recent":
                rows[-1]["timestamp"] = "2026-02-01T00:00:00Z"
            (sessions / (id_ + ".jsonl")).write_text("".join(json.dumps(row) + "\n" for row in rows))
        before = {p.name: p.read_bytes() for p in sessions.glob("*.jsonl")}
        projects = home / "projects.json"
        projects.write_text(json.dumps({"projects": [{"path": str(first)}, {"path": str(second)}],
                                        "threads": {"hidden": {"archived": True}, "other": {"pinned": True}}}))
        env = dict(HOME=tmp, PATH=os.environ["PATH"], DISPLAY=display, QT_CODING_AGENT_DIR=str(home),
                   XDG_RUNTIME_DIR=tmp, WGPU_BACKEND="vulkan", PI_OFFLINE="1")
        def shot(ui, name):
            time.sleep(1.2)
            path = out / (name + ".png")
            subprocess.run(["import", "-display", display, "-window", hex(ui.win), str(path)], check=True)
            text = subprocess.check_output(["tesseract", str(path), "stdout"], stderr=subprocess.DEVNULL, text=True)
            (out / (name + ".txt")).write_text(text)
            return text
        def word_pos(name, word, below=0):
            path = out / (name + ".png")
            lines = subprocess.check_output(["tesseract", str(path), "stdout", "tsv"], stderr=subprocess.DEVNULL, text=True).splitlines()
            for line in lines[1:]:
                cells = line.split("\t")
                if len(cells) == 12 and cells[11] == word:
                    x, y, width, height = map(int, cells[6:10])
                    if x < 270 and y >= below:
                        return x + width // 2, y + height // 2
            raise AssertionError(f"Cannot find {word} in {path}")
        def click_word(ui, name, word, below=0):
            ui.click(*word_pos(name, word, below))
        with child([binary, "--cwd", first, "--session-dir", sessions, "--session", sessions / "first.jsonl"], env=env, cwd=first) as app:
            ui = Desktop(d, window(display, app))
            ui.click(170, 66)
            shot(ui, "threads")
            for _ in range(80):
                data = json.loads(projects.read_text())
                identity = next((p.get("identity") for p in data["projects"] if p["path"] == str(second)), None)
                if identity and data.get("project_threads", {}).get(identity, {}).get("hidden", {}).get("archived"):
                    break
                time.sleep(.1)
            else:
                raise AssertionError("legacy archived flag was not assigned to its project")
            click_word(ui, "threads", "project-second")
            text = shot(ui, "expanded")
            assert "Other conversation" in text, text
            assert "Archived secret" not in text, text
            assert "Recent conversation" in text, text
            assert word_pos("expanded", "Other")[1] < word_pos("expanded", "Recent")[1], "Pinned thread did not precede the more recent thread"
            if not actions:
                click_word(ui, "expanded", "Archived", below=300)
                text = shot(ui, "archive-expanded")
                assert "Archived secret" in text, text
                click_word(ui, "archive-expanded", "Archived", below=300)
                ui.click(90, 134)
                for letter in "cobalt":
                    ui.key(letter)
                    time.sleep(.06)
                text = shot(ui, "archive-search")
                assert "Archived secret" in text and "Recent conversation" not in text, text
                click_word(ui, "archive-search", "Archived", below=240)
                for _ in range(80):
                    info = subprocess.check_output(["xwininfo", "-display", display, "-id", hex(ui.win)], text=True)
                    if "project-second" in info:
                        break
                    time.sleep(.1)
                else:
                    raise AssertionError("Archived search result did not open")
                shot(ui, "archive-opened")
                ui.click(73, 24)
                for _ in range(80):
                    info = subprocess.check_output(["xwininfo", "-display", display, "-id", hex(ui.win)], text=True)
                    if "project-first" in info:
                        break
                    time.sleep(.1)
                ui.click(170, 66)
                loaded_text = shot(ui, "archive-loaded-search")
                assert "Archived secret" in loaded_text, loaded_text
                ui.click(90, 134)
                for _ in range(6): ui.key("BackSpace")
                cleared = shot(ui, "cleared-search")
                if "Other conversation" not in cleared:
                    click_word(ui, "cleared-search", "project-second")
                shot(ui, "expanded")
            if actions:
                ui.click(80, 256)
                for _ in range(80):
                    info = subprocess.check_output(["xwininfo", "-display", display, "-id", hex(ui.win)], text=True)
                    if "project-second" in info:
                        break
                    time.sleep(.1)
                else:
                    raise AssertionError("New thread did not open the sibling project")
                shot(ui, "new-thread")
                ui.click(170, 66)
                shot(ui, "new-thread-list")
                crop = out / "new-thread-list-crop.png"
                subprocess.run(["convert", str(out / "new-thread-list.png"), "-crop", "250x115+0+155", "-resize", "300%", str(crop)], check=True)
                text = subprocess.check_output(["tesseract", str(crop), "stdout"], stderr=subprocess.DEVNULL, text=True)
                assert "Other conversation" in text and "New thread" in text, text
                ui.click(73, 24)
                for _ in range(80):
                    info = subprocess.check_output(["xwininfo", "-display", display, "-id", hex(ui.win)], text=True)
                    if "project-first" in info:
                        break
                    time.sleep(.1)
                else:
                    raise AssertionError("Back did not return to the first project")
                ui.click(170, 66)
                shot(ui, "returned")
                text = shot(ui, "remove-ready")
                if "Remove project" not in text:
                    click_word(ui, "remove-ready", "project-second")
                    shot(ui, "remove-ready")
                ui.click(192, 256)
                for _ in range(80):
                    data = json.loads(projects.read_text())
                    if not any(p["path"] == str(second) and not p.get("hidden", False) for p in data["projects"]):
                        break
                    time.sleep(.1)
                else:
                    raise AssertionError("Sibling registration was not removed")
                shot(ui, "removed")
                assert {p.name: p.read_bytes() for p in sessions.glob("*.jsonl")} == before
                print(f"{fingerprint(binary)} sibling creation/removal captured")
                return
            click_word(ui, "expanded", "Other")
            for _ in range(80):
                info = subprocess.check_output(["xwininfo", "-display", display, "-id", hex(ui.win)], text=True)
                if "project-second" in info:
                    break
                time.sleep(.1)
            else:
                raise AssertionError("click did not open the other project")
            text = shot(ui, "opened")
            assert "Other conversation" in text, text
            assert {p.name: p.read_bytes() for p in sessions.glob("*.jsonl")} == before
            (out / "projects.json").write_text(projects.read_text())
    print(f"{fingerprint(binary)} grouped thread screenshots captured")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--actions", action="store_true", help="create a sibling thread and remove its project")
    args = parser.parse_args()
    check(args.binary.resolve(strict=True), args.output.resolve(), args.actions)
