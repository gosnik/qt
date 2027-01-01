"""Local Novelist installation and clipboard for the isolated desktop gates."""
import os
from pathlib import Path
import subprocess as sp
import sys
import time
from qt_xvfb import XT, X


def install(editor, cli):
    fixture = editor["desktop"].__wrapped__.__globals__["fixture"]


    def activate(root, port, source):
        home = fixture(root, port, source)
        project = root / "project-first"
        env = dict(HOME=str(root), QT_CODING_AGENT_DIR=str(home), PATH=os.environ["PATH"])

        def workbench(*cmd):
            return sp.check_output([cli.resolve(), "workbench", *cmd], cwd=project,
                                   env=env, text=True).strip()

        package = root / "novelist.wspkg"
        pin = workbench("pack", Path("examples/workbenches/novelist").resolve(), package)
        workbench("install", package, pin)
        workbench("enable", pin)
        workbench("activate", pin, "graph.story.read", "layout.compose", "manuscript.ui")
        return home


    editor["desktop"].__wrapped__.__globals__["fixture"] = activate

def copy(ui, display):
    code = X.XKeysymToKeycode(ui.d, X.XStringToKeysym(b"Control_L"))
    XT.XTestFakeKeyEvent(ui.d, code, 1, 0)
    X.XFlush(ui.d)
    time.sleep(.15)
    ui.key("c")
    time.sleep(.2)
    XT.XTestFakeKeyEvent(ui.d, code, 0, 0)
    X.XFlush(ui.d)
    time.sleep(.35)
    return sp.check_output([sys.executable, "-c",
        "import tkinter as t,sys; r=t.Tk(); r.withdraw(); "
        "sys.stdout.buffer.write(r.clipboard_get().encode())"],
        env=dict(os.environ, DISPLAY=display), timeout=3).decode()

