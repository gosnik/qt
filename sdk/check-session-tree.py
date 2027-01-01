"""Exercise session tree on private Xvfb."""

import argparse
import json
import os
from pathlib import Path
import subprocess
import tempfile
import time
from qt_xvfb import Desktop, child, fingerprint, private_display, window


def check(binary, out):
    out.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory() as tmp, private_display(60) as (display, d):
        root = Path(tmp)
        home, project, sessions = (
            root / x for x in ("agent", "project-first", "sessions")
        )
        for p in (home, project, sessions):
            p.mkdir()
        rows = [
            {
                "type": "session",
                "version": 3,
                "id": "first",
                "timestamp": "2026-01-01T00:00:00Z",
                "cwd": str(project),
            },
            {
                "type": "message",
                "id": "u",
                "parentId": None,
                "timestamp": "2026-01-01T00:00:01Z",
                "message": {"role": "user", "content": "Saved question"},
            },
            {
                "type": "message",
                "id": "a",
                "parentId": "u",
                "timestamp": "2026-01-01T00:00:02Z",
                "message": {
                    "role": "assistant",
                    "content": [{"type": "text", "text": "Saved answer"}],
                    "provider": "fixture",
                    "model": "test",
                    "usage": {},
                    "stopReason": "stop",
                },
            },
            {
                "type": "session_info",
                "id": "n",
                "parentId": "a",
                "timestamp": "2026-01-01T00:00:03Z",
                "name": "Saved thread",
            },
        ]
        rows.extend(
            [
                {
                    "type": "message",
                    "id": "u2",
                    "parentId": "a",
                    "timestamp": "2026-01-01T00:00:04Z",
                    "message": {"role": "user", "content": "Alternative question"},
                },
                {
                    "type": "message",
                    "id": "a2",
                    "parentId": "u2",
                    "timestamp": "2026-01-01T00:00:05Z",
                    "message": {
                        "role": "assistant",
                        "content": [{"type": "text", "text": "Alternative answer"}],
                        "provider": "fixture",
                        "model": "test",
                        "usage": {},
                        "stopReason": "stop",
                    },
                },
                {
                    "type": "message",
                    "id": "u3",
                    "parentId": "a",
                    "timestamp": "2026-01-01T00:00:06Z",
                    "message": {"role": "user", "content": "Other branch"},
                },
                {
                    "type": "label",
                    "id": "l",
                    "parentId": "u3",
                    "targetId": "a2",
                    "label": "Alternative",
                    "timestamp": "2026-01-01T00:00:07Z",
                },
            ]
        )
        session = sessions / "first.jsonl"
        session.write_text("".join(json.dumps(r) + "\n" for r in rows))
        env = dict(
            HOME=tmp,
            PATH=os.environ["PATH"],
            DISPLAY=display,
            QT_CODING_AGENT_DIR=str(home),
            XDG_RUNTIME_DIR=tmp,
            WGPU_BACKEND="vulkan",
            PI_OFFLINE="1",
        )
        with child(
            [binary, "--cwd", project, "--session-dir", sessions, "--session", session],
            env=env,
            cwd=project,
        ) as app:
            ui = Desktop(d, window(display, app))

            def shot(name):
                time.sleep(0.7)
                subprocess.run(
                    [
                        "import",
                        "-display",
                        display,
                        "-window",
                        hex(ui.win),
                        str(out / (name + ".png")),
                    ],
                    check=True,
                )

            shot("initial")
            original = session.read_bytes()
            steps = [
                "click:1036,105",
                "click:1075,761",
                "type:/tree",
                "key:Return",
                "click:86,98",
                "type:Alternative",
                "click:141,156",
                "click:55,238",
            ]
            for index, step in enumerate(steps):
                name, value = step.split(":", 1)
                if name == "type":
                    for c in value:
                        ui.key(
                            {"/": "slash", " ": "space"}.get(c, c.lower()),
                            "Shift_L" if c.isupper() else None,
                        )
                        time.sleep(0.12)
                elif name == "key":
                    ui.key(value)
                else:
                    ui.click(*map(int, value.split(",")))
                shot(f"{index:02d}-{name}")

            def visible(name):
                return subprocess.check_output(
                    ["tesseract", out / (name + ".png"), "stdout"],
                    text=True,
                    stderr=subprocess.DEVNULL,
                ).lower()

            filtered = visible("05-type")
            assert (
                "alternative question" in filtered and "alternative answer" in filtered
            ), filtered
            moved = visible("07-click")
            assert (
                "moved to selected branch" in moved
                and "alternative answer" in moved
                and "other branch" not in moved
            ), moved
            actual = [json.loads(line) for line in session.read_text().splitlines()]
            # Prompt history may change, branch identities and existing messages may not.
            assert [(r["id"], r.get("parentId")) for r in actual] == [
                (r["id"], r.get("parentId")) for r in rows
            ]
            for old, new in zip(rows, actual):
                if "message" in old:
                    assert old["message"]["content"] == new["message"]["content"]
            (out / "session-status.json").write_text(
                json.dumps(
                    dict(
                        original_bytes_unchanged=session.read_bytes() == original,
                        entries_preserved=len(rows),
                    )
                )
            )
    print(f"{fingerprint(binary)} session tree screenshots captured")


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("binary", type=Path)
    p.add_argument("output", type=Path)
    a = p.parse_args()
    check(a.binary.resolve(strict=True), a.output.resolve())
