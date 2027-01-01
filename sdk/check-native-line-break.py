#!/usr/bin/env python3
"""Round-trip one line break through QT's own native Wayland clipboard."""
import argparse
import json
from pathlib import Path
import runpy
import subprocess
import time


def check(binary, out):
    editor = runpy.run_path(str(Path(__file__).with_name("measure-editor.py")))
    out.mkdir(parents=True, exist_ok=True)
    results = {}
    for layout in ("compose", "focus"):
        with editor["desktop"](binary.resolve(), 60, wayland=True) as (ui, env, server, root):
            path = root / "project-first/article.md"
            original = "海 霧\r\n\r\nTail café.\r\n"
            path.write_bytes(original.encode())
            editor["palette"](ui, "article")
            editor["palette"](ui, "compose")
            if layout == "focus":
                editor["palette"](ui, layout)

            def key(name, modifier=None):
                ui.key(name, modifier)
                time.sleep(.3)

            def save(step, expected):
                key("s", "Control_L")
                time.sleep(.6)
                actual = path.read_bytes().decode()
                results[layout + "_" + step] = dict(expected=expected, actual=actual,
                                                     passed=actual == expected)

            ui.click(410, 209)
            key("Home", "Control_L")
            key("End")
            key("Right", "Shift_L")
            key("c", "Control_L")
            # A second client must be able to read the exact payload without
            # adding a trailing newline of its own.
            copied = subprocess.check_output(
                ["wl-paste", "--no-newline", "--type", "text"], env=env, timeout=5
            ).decode()
            results[layout + "_copy"] = dict(expected="\n", actual=copied, passed=copied == "\n")
            key("Home", "Control_L")
            key("Right")
            key("Right", "Shift_L")
            key("v", "Control_L")
            pasted = original.replace("海 霧", "海\r\n霧")
            save("paste", pasted)
            subprocess.run(["grim", out / (layout + ".png")], env=env, check=True)
            key("x", "Shift_L")
            save("caret", pasted.replace("霧", "X霧"))
            key("z", "Control_L")
            save("undo_typing", pasted)
            key("z", "Control_L")
            save("undo_paste", original)
            key("y", "Control_L")
            save("redo", pasted)
            if server.streams or (path.parent / "novel.json").exists():
                raise RuntimeError("Unexpected request or manuscript metadata")
            (out / "result.json").write_text(json.dumps(results, ensure_ascii=False, indent=2) + "\n")

    failed = [name for name, result in results.items() if not result["passed"]]
    if failed:
        raise SystemExit("FAIL: " + ", ".join(failed))
    print("PASS native Wayland line break, caret, Undo and Redo in Compose and Focus")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("output", type=Path)
    args = parser.parse_args()
    check(args.binary, args.output)
