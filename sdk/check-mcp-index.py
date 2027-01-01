"""Exercise the desktop MCP and project Index panels on a private Xvfb display.

Usage: python3 sdk/check-mcp-index.py PATH_TO_QT PATH_TO_QT_MCP_MOCK_SERVER OUTPUT
Requires Xvfb, ImageMagick import, tesseract and the Vulkan desktop runtime.
"""
import argparse
import csv
import io
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import time

from qt_xvfb import Desktop, X, child, fingerprint, private_display, window


def check(binary, mock, output, pagination=False):
    output.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory() as tmp, private_display(60) as (display, d):
        root = Path(tmp)
        home, project = root / "home", root / "project-first"
        home.mkdir()
        project.mkdir()
        if pagination:
            fixture = root / "paged.py"
            fixture.write_text("""import sys,json
for line in sys.stdin:
    q=json.loads(line)
    if 'id' not in q: continue
    method=q.get('method')
    if method=='initialize': result={'protocolVersion':'2025-03-26','capabilities':{'resources':{}},'serverInfo':{'name':'paged','version':'1'}}
    elif method=='resources/list':
        cursor=q.get('params',{}).get('cursor')
        result={'resources':[{'uri':'fixture://'+('second' if cursor else 'first'),'name':'Second' if cursor else 'First','mimeType':'text/plain'}], 'nextCursor':'again'}
    elif method=='resources/read': result={'contents':[{'uri':q['params']['uri'],'text':'Paged content'}]}
    elif method=='tools/list': result={'tools':[]}
    else: result={}
    print(json.dumps({'jsonrpc':'2.0','id':q['id'],'result':result}),flush=True)
""")
            servers = {name: {"command": sys.executable, "args": [str(fixture)]}
                       for name in ("alpha", "beta")}
        else:
            servers = {"mock": {"command": str(mock)}, "broken": {"command": str(root / "missing")}}
        (project / ".mcp.json").write_text(json.dumps({"mcpServers": servers}))
        (project / "a.ts").write_text("export function alpha() { return beta(); }\n")
        (project / "b.ts").write_text("export function beta() { return 42; }\n")
        (home / "models.json").write_text(json.dumps({"providers": {"openrouter": {
            "apiKey": "fixture", "baseUrl": "http://127.0.0.1:9"}}}))
        (home / "settings.json").write_text(json.dumps({"defaultProvider": "openrouter", "defaultModel": "test/model"}))
        env = dict(HOME=tmp, PATH=os.environ["PATH"], DISPLAY=display,
                   QT_CODING_AGENT_DIR=str(home), XDG_RUNTIME_DIR=tmp, WGPU_BACKEND="vulkan", PI_OFFLINE="1")
        with child([binary, "--cwd", project, "--no-extensions", "--model", "openrouter/test/model"],
                   env=env, cwd=project) as app:
            ui = Desktop(d, window(display, app))
            X.XResizeWindow(d, ui.win, 1320, 990)
            X.XFlush(d)
            time.sleep(5)

            def shot(name):
                time.sleep(1.5)
                path = output / (name + ".png")
                subprocess.run(["import", "-display", display, "-window", hex(ui.win), path], check=True)
                return subprocess.check_output(["tesseract", path, "stdout"], text=True,
                                               stderr=subprocess.DEVNULL).lower()

            def type_text(s):
                for ch in s:
                    ui.key({"/": "slash", " ": "space", "-": "minus", ".": "period"}.get(ch, ch))
                    time.sleep(.025)

            def panel(command):
                ui.click(990, 65)
                time.sleep(.5)
                ui.click(1035, 105)
                time.sleep(.5)
                ui.click(1080, 860)
                ui.key("a", "Control_L")
                type_text("/" + command)
                time.sleep(.5)
                ui.click(966, 922)
                time.sleep(2)

            def click_label(label, last=False):
                path = output / "_locate.png"
                subprocess.run(["import", "-display", display, "-window", hex(ui.win), path], check=True)
                rows = list(csv.DictReader(io.StringIO(subprocess.check_output(
                    ["tesseract", path, "stdout", "tsv"], text=True, stderr=subprocess.DEVNULL)), delimiter="\t"))
                words = label.lower().split()
                matches = []
                for i in range(len(rows) - len(words) + 1):
                    group = rows[i:i + len(words)]
                    if [r["text"].lower() for r in group] == words:
                        matches.append(group[0])
                if not matches:
                    raise AssertionError(f"Missing control: {label}")
                row = matches[-1 if last else 0]
                ui.click(int(row["left"]) + int(row["width"]) // 2,
                         int(row["top"]) + int(row["height"]) // 2)
                time.sleep(1.5)

            shot("initial")
            panel("mcp")
            if pagination:
                shot("paged-start")
                click_label("Browse resources")
                first = shot("first-page")
                assert "first" in first, first
                click_label("Next resources page")
                second = shot("second-page")
                assert "second" in second and "first" in second, second
                # Repeated cursor must not offer another continuation.
                assert "next resources page" not in second and "repeated a cursor" in second, second
                ui.click(1020, 592)
                time.sleep(1)
                read = shot("paged-read")
                assert "paged content" in read and "first" in read, read
                click_label("Browse resources", last=True)
                switched = shot("switched")
                assert "beta" in switched and "second" not in switched, switched
                click_label("Next resources page")
                shot("switched-second")
                print(f"Verified pagination {fingerprint(binary)}; evidence in {output}")
                return
            mcp = shot("mcp")
            assert "connected" in mcp and "failed" in mcp, mcp
            click_label("Reconnect", last=True)
            assert "reconnect" in shot("reconnected")
            click_label("Browse resources", last=True)
            resources = shot("resources")
            assert "readme" in resources, resources
            click_label("readme", last=True)
            read = shot("read")
            assert "mock readme" in read and "mcp resource" in read, read
            panel("index")
            index = shot("index")
            assert "generation" in index and "files" in index, index
            click_label("Symbol")
            ui.click(1090, 427)
            ui.key("a", "Control_L")
            type_text("beta")
            click_label("Run query")
            result = shot("symbol")
            assert "beta" in result, result
            click_label("Analyze file")
            ui.click(1090, 427)
            ui.key("a", "Control_L")
            type_text("a.ts")
            click_label("Run query")
            result = shot("analyze")
            assert "alpha" in result, result
            click_label("References")
            ui.click(1090, 427)
            ui.key("a", "Control_L")
            type_text("beta")
            click_label("Run query")
            result = shot("references")
            assert "beta" in result, result
            ui.click(1220, 369)
            time.sleep(.5)
            ui.click(1090, 427)
            ui.key("a", "Control_L")
            type_text("alpha")
            click_label("Run query")
            result = shot("search")
            assert "search" in result and "alpha" in result, result
            ui.click(1190, 327)
            assert "rescan" in shot("rescan")
    print(f"Verified {fingerprint(binary)}; evidence in {output}")


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("binary", type=Path)
    p.add_argument("mock", type=Path)
    p.add_argument("output", type=Path)
    p.add_argument("--pagination", action="store_true")
    a = p.parse_args()
    check(a.binary.resolve(strict=True), a.mock.resolve(strict=True), a.output.resolve(), a.pagination)
