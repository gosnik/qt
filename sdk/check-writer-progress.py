#!/usr/bin/env python3
"""Check Today progress against visible prose in a disposable manuscript."""
import argparse
from datetime import date
import re
import json
import os
from pathlib import Path
import runpy
import subprocess as sp
import sys
import time

from qt_novelist import install
from qt_xvfb import MARKDOWN_BUTTON, Desktop, X, XT, child, window

p = argparse.ArgumentParser(description=__doc__)
p.add_argument('binary', type=Path)
p.add_argument('output', type=Path)
p.add_argument('cli', type=Path)
p.add_argument('--legacy', action='store_true', help='Carry two previously earned source words')
a = p.parse_args()
a.output.mkdir(parents=True, exist_ok=True)
editor = runpy.run_path(str(Path(__file__).with_name('measure-editor.py')))
install(editor, a.cli)
scope = editor['desktop'].__wrapped__.__globals__
fixture = scope['fixture']
raw = 'Café [blue sea](port.md "Tide") today'
title = raw.replace('Tide', 'high Tide')
prose = title + ' dawn'

def prepare(root, port, source):
    home = fixture(root, port, source)
    project = root / 'project-first'
    book = dict(project=True, title="Harbour", daily_target=500,
                scenes=[dict(id="scene-001", file="article.md", title="The last crossing",
                             chapter="1 · The crossing", status="Draft")])
    if a.legacy:
        folder = project / ".qt"
        folder.mkdir(exist_ok=True)
        (folder / f"words-{date.today()}.txt").write_bytes(b"3")
    (project / 'novel.json').write_text(json.dumps(book))
    (project / 'article.md').write_text(raw)
    return home

scope['fixture'] = prepare
with editor['desktop'](a.binary.resolve(), 60) as (ui, display, server, root):
    project = root / 'project-first'
    path = project / 'article.md'
    env = dict(os.environ, HOME=str(root), QT_CODING_AGENT_DIR=str(root / 'qt'),
               XDG_RUNTIME_DIR=str(root), DISPLAY=display, WGPU_BACKEND='vulkan')
    env.pop('WAYLAND_DISPLAY', None)

    def shot(name):
        time.sleep(1)
        image = a.output / (name + '.png')
        sp.run(['import', '-display', display, '-window', hex(ui.win), image], check=True)
        text = sp.check_output(['tesseract', image, 'stdout', '--psm', '11'],
                               text=True, stderr=sp.DEVNULL)
        print(name, repr(text), flush=True)
        return text

    def paste(value):
        with sp.Popen([sys.executable, '-c',
                       'import tkinter as t,sys; r=t.Tk(); r.withdraw(); '
                       'r.clipboard_clear(); r.clipboard_append(sys.argv[1]); '
                       'r.update(); print("ready",flush=True); r.mainloop()', value],
                      env=env, stdout=sp.PIPE) as owner:
            assert owner.stdout.readline().strip() == b'ready'
            for key in ('a', 'v'):
                control = X.XKeysymToKeycode(ui.d, X.XStringToKeysym(b'Control_L'))
                XT.XTestFakeKeyEvent(ui.d, control, 1, 0)
                X.XFlush(ui.d)
                time.sleep(.15)
                ui.key(key)
                time.sleep(.15)
                XT.XTestFakeKeyEvent(ui.d, control, 0, 0)
                X.XFlush(ui.d)
                time.sleep(.2)
            time.sleep(.5)
            owner.terminate()

    def save(expected):
        ui.key('s', 'Control_L')
        deadline = time.monotonic() + 8
        while path.read_bytes() != expected.encode():
            if time.monotonic() > deadline:
                raise AssertionError(('disk bytes', path.read_bytes(), expected.encode()))
            time.sleep(.1)

    editor['palette'](ui, 'article')
    editor['palette'](ui, 'compose')
    first = shot('initial')
    ui.click(544, 816)  # View in the manuscript footer
    shot('view')
    ui.click(566, 785)  # Autosave
    time.sleep(.3)
    ui.key('Escape')
    time.sleep(.3)
    ui.click(*MARKDOWN_BUTTON)  # Markdown source
    ui.click(410, 209)
    paste(title)
    live_title = shot('live-title')
    assert path.read_bytes() == raw.encode(), 'Expected unsaved metadata edit'
    save(title)
    after_title = shot('title')
    paste(prose)
    live_prose = shot('live-prose')
    assert path.read_bytes() == title.encode(), 'Expected unsaved prose edit'
    save(prose)
    after_prose = shot('prose')
    baseline = {f.name: f.read_bytes() for pattern in ('words-*.txt', 'prose-words-*.txt')
                for f in (project / '.qt').glob(pattern)}
    print('baseline files', baseline, flush=True)
    assert baseline
    if a.legacy:
        assert baseline[f'words-{date.today()}.txt'] == b'3'
    # Start a second process against the same private project and agent home.
    os.kill(server.app_pid, 15)
    time.sleep(2)
    with child([a.binary.resolve(), '--cwd', project, '--no-extensions'], env=env,
               cwd=root, stderr=(a.output / 'restart.log').open('wb')) as app:
        ui = Desktop(ui.d, window(display, app))
        time.sleep(2)
        editor['palette'](ui, 'article')
        restarted = shot('restart')
        assert path.read_bytes() == prose.encode()
        for name, data in baseline.items():
            assert (project / '.qt' / name).read_bytes() == data
    def today(text):
        m = re.search(r'today\s*\+\s*(\d+)\s*/\D*500', text, re.I)
        return int(m.group(1)) if m else None
    observed = list(map(today, (first, live_title, after_title, live_prose, after_prose, restarted)))
    print('Today', observed, flush=True)
    initial = 2 if a.legacy else 0
    assert observed == [initial] * 3 + [initial + 1] * 3, observed
    assert baseline[f'prose-words-{date.today()}.txt'] == str(4 - initial).encode()
print('PASS visible prose Today and restart')
