"""Older tool summaries and thinking choices on an isolated Linux display."""

import argparse
import csv
import io
import json
import os
from pathlib import Path
import subprocess
import tempfile
import time
from qt_xvfb import Desktop, X, XT, child, fingerprint, private_display, window


def check(binary, out, disabled):
    out.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory() as tmp, private_display(60) as (display, d):
        root = Path(tmp)
        home, project = root / "qt", root / "project-first"
        (home / "sessions").mkdir(parents=True)
        project.mkdir()
        if disabled:
            (home / "settings.json").write_text(
                json.dumps({"terminal": {"toolEntryCompactionEnabledTools": []}})
            )
        session = home / "sessions" / "rows.jsonl"
        rows = [
            dict(
                type="session",
                version=3,
                id="rows",
                timestamp="2026-12-29T00:00:00Z",
                cwd=str(project),
            )
        ]

        def add(role, content, **fields):
            index = len(rows)
            rows.append(
                dict(
                    type="message",
                    id=f"r{index}",
                    parentId=f"r{index - 1}" if index > 1 else None,
                    message=dict(role=role, content=content, **fields),
                )
            )

        add("user", "Review notes")
        for key, name, size in [
            ("Over", "bash", 241),
            ("Exact", "bash", 240),
            ("Read", "read", 241),
        ]:
            add(
                "assistant",
                [
                    dict(
                        type="toolCall",
                        id=key,
                        name=name,
                        arguments=dict(command=key + " marker"),
                    )
                ],
                stopReason="toolUse",
            )
            add(
                "toolResult",
                [dict(type="text", text="é" * size)],
                toolCallId=key,
                toolName=name,
                isError=False,
            )
        add(
            "assistant",
            [
                dict(type="thinking", thinking="Earlier reasoning"),
                dict(type="thinking", thinking="Latest reasoning"),
            ],
            stopReason="stop",
        )
        for i in range(48):
            add("user", f"Anchor {i}")
        source = "".join(json.dumps(row) + "\n" for row in rows)
        session.write_text(source)
        env = dict(
            HOME=tmp,
            PATH=os.environ["PATH"],
            DISPLAY=display,
            QT_CODING_AGENT_DIR=str(home),
            XDG_RUNTIME_DIR=tmp,
            WGPU_BACKEND="vulkan",
        )
        with child(
            [
                binary,
                "--cwd",
                project,
                "--no-extensions",
                "--offline",
                "--session",
                session,
            ],
            env=env,
            cwd=root,
        ) as app:
            ui = Desktop(d, window(display, app))
            X.XResizeWindow(d, ui.win, 1320, 990)
            X.XFlush(d)

            def shot(label):
                time.sleep(0.65)
                path = out / (label + ".png")
                subprocess.run(
                    ["import", "-display", display, "-window", hex(ui.win), path],
                    check=True,
                )
                data = subprocess.check_output(
                    ["tesseract", path, "stdout", "tsv"],
                    stderr=subprocess.DEVNULL,
                    text=True,
                )
                return list(csv.DictReader(io.StringIO(data), delimiter="\t"))

            def hits(words, label):
                return [
                    (
                        int(r["left"]) + int(r["width"]) // 2,
                        int(r["top"]) + int(r["height"]) // 2,
                    )
                    for r in words
                    if r["text"].strip(".,›").lower() == label and int(r["left"]) > 930
                ]

            def older():
                time.sleep(0.75)
                XT.XTestFakeMotionEvent(d, -1, 1150, 375, 0)
                for _ in range(70):
                    for down in (1, 0):
                        XT.XTestFakeButtonEvent(d, 4, down, 0)
                X.XFlush(d)
                words = shot("top")
                ui.click(*hits(words, "older")[0])
                time.sleep(0.4)

            time.sleep(0.9)
            ui.click(1036, 105)
            older()
            words = shot("older")
            assert hits(words, "latest") and not hits(words, "earlier")
            ui.click(*hits(words, "thinking")[0])
            words = shot("expanded")
            assert hits(words, "earlier")
            ui.click(*hits(words, "thinking")[1])
            words = shot("choice")
            assert not hits(words, "reasoning")[1:] and hits(words, "earlier")
            ui.click(*hits(words, "newer")[0])
            older()
            words = shot("restored")
            assert hits(words, "earlier") and len(hits(words, "reasoning")) == 1
            ui.click(*hits(words, "over")[0])
            words = shot("oversized")
            assert bool(hits(words, "arguments")) == disabled
            if disabled:
                ui.click(*hits(words, "over")[0])
                words = shot("recollapsed")
            ui.click(*hits(words, "exact")[0])
            assert hits(shot("exact"), "arguments")
            assert source == session.read_text()
        print(f"{fingerprint(binary)} older row behavior verified, disabled={disabled}")


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("binary", type=Path)
    parser.add_argument("out", type=Path)
    parser.add_argument("--disabled", action="store_true")
    a = parser.parse_args()
    check(a.binary.resolve(strict=True), a.out.resolve(), a.disabled)
