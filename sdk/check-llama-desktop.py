#!/usr/bin/env python3
"""Private Xvfb native llama.cpp desktop gate using an existing GGUF."""
import argparse
import json
import os
import runpy
from pathlib import Path
import subprocess as sp
import tempfile
import time
from qt_xvfb import Desktop, child, private_display, window

p = argparse.ArgumentParser(description=__doc__)
p.add_argument("binary", type=Path)
p.add_argument("output", type=Path)
p.add_argument("model", type=Path)
a = p.parse_args()
a.output.mkdir(parents=True, exist_ok=True)
editor = runpy.run_path(str(Path(__file__).with_name("measure-editor.py")))
scope = editor["desktop"].__wrapped__.__globals__
fixture = scope["fixture"]
def configure(root, port, source):
    home = fixture(root, port, source)
    (home / "settings.json").write_text(json.dumps({"llama": {"models": [{"id":"smol", "name":"Smol", "path":str(a.model.resolve()), "contextWindow":2048}], "backend":{"enabled":True,"gpuLayers":0}, "generation":{"temperature":0, "maxOutputTokens":24}}}))
    return home
scope["fixture"] = configure
spawn = scope["child"]
def isolated_child(args, **kwargs):
    return spawn([*args, "--no-tools", "--system-prompt", "Be concise."], **kwargs)
scope["child"] = isolated_child
with editor["desktop"](a.binary.resolve(), 60) as (ui, display, server, root):
    def shot(name):
        time.sleep(1)
        path = a.output / (name + ".png")
        sp.run(["import", "-display", display, "-window", hex(ui.win), path], check=True)
        return sp.check_output(["tesseract", path, "stdout", "--psm", "11"], text=True, stderr=sp.DEVNULL).lower()
    ui.click(1035, 106)
    ui.click(1050, 750)
    for c in "/llama": ui.key({"/":"slash"}.get(c,c))
    ui.key("Return")
    shot("llama")
    ui.click(1033, 175)
    shot("models")
    ui.click(1024, 323)
    time.sleep(3)
    shot("loaded")
    assert "loaded llama/smol" in shot("loaded-check")
    ui.click(970, 323)
    shot("selected")
    ui.click(1110, 175)
    shot("playground")
    ui.click(1020, 280)
    for c in "say hello": ui.key({" ":"space"}.get(c,c))
    ui.click(1040, 360)
    time.sleep(4)
    shot("generated")

    ui.click(1033, 175)
    ui.click(1092, 323)
    time.sleep(1)
    assert "chat model set to llama/smol" in shot("use-in-chat")
    ui.click(995, 66)
    ui.click(1035, 106)
    shot("chat")
    ui.click(1050, 750)
    for c in "say hello": ui.key({" ":"space"}.get(c,c))
    ui.key("Return")
    for _ in range(30):
        time.sleep(2)
        result = shot("chat-response")
        if "completed" in result or "failed" in result:
            break
    assert "completed" in result and "message" in result and "hello" in result, result
    assert len(server.streams) == 0
    print("PASS native Smol load, select, use in chat and generated response; no loopback provider requests")
